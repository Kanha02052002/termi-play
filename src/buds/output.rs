//! What kind of output Windows plays to now, and what it knows about it. Only asks; nothing is opened, played or changed.
//! Every call here can take a while, so only the thread of `link` makes them.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Speakers,
    Wired,
    Usb,
    Screen,
    /// Bluetooth headphones.
    Wireless,
    /// Earphones with a case.
    Buds,
    /// Windows doesn't say what it is, or it is only a program.
    Other,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Output {
    /// Windows' own name for it. Not for people, and not for the log.
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// The Bluetooth address, when it is a Bluetooth device. Never shown or logged.
    pub address: Option<u64>,
    /// The Bluetooth services Windows has found on it.
    pub services: Vec<u128>,
    /// Who gave the maker its number (1 Bluetooth, 2 USB), the maker, and the product.
    pub product: Option<(u16, u16, u16)>,
    /// Percent, as the headphones tell Windows for calls.
    pub battery: Option<u8>,
}

impl Output {
    /// The same whenever this device is back. Of a Bluetooth device it holds the address, so it isn't for the log.
    pub fn key(&self) -> String {
        self.address.map_or_else(|| self.id.clone(), |a| format!("bluetooth:{a:012x}"))
    }

    pub fn airpods(&self) -> bool {
        matches!(self.product, Some((1, 0x004c, _) | (2, 0x05ac, _))) || self.name.to_lowercase().contains("airpods")
    }
}

/// The kind, from the form Windows gives the output, the bus it hangs on, and a Bluetooth device's class and name.
/// Where Windows can't tell headphones in the jack from speakers, they are speakers.
fn kind(form: Option<u32>, bus: &str, class: Option<u32>, name: &str) -> Kind {
    const SPEAKERS: u32 = 1;
    const LINE: u32 = 2;
    const HEADPHONES: u32 = 3;
    const HEADSET: u32 = 5;
    const DIGITAL: u32 = 8;
    const SCREEN: u32 = 9;
    let bus = bus.to_ascii_uppercase();
    if bus.starts_with("BTH") {
        // Class 4 is sound and pictures. In it, 5 is a loudspeaker, 1, 2 and 6 are worn on the head, and 8 is a car.
        let loud = match class.filter(|c| c >> 8 & 31 == 4).map(|c| c >> 2 & 63) {
            Some(5 | 8) => true,
            Some(1 | 2 | 6) => false,
            _ => form == Some(SPEAKERS),
        };
        return if loud { Kind::Speakers } else if in_a_case(name) { Kind::Buds } else { Kind::Wireless };
    }
    match form {
        // These buses are for what only exists in Windows.
        _ if bus == "ROOT" || bus == "SWD" => Kind::Other,
        Some(SCREEN) => Kind::Screen,
        _ if bus == "USB" => Kind::Usb,
        Some(HEADPHONES | HEADSET) => Kind::Wired,
        Some(SPEAKERS | LINE | DIGITAL) => Kind::Speakers,
        _ => Kind::Other,
    }
}

/// Whether the name says so. The others show it when they tell the battery of each part.
fn in_a_case(name: &str) -> bool {
    let n = name.to_lowercase();
    (n.contains("buds") || n.contains("airpods") || n.contains("earbuds")) && !n.contains("airpods max")
}

/// The address in Windows' name of a Bluetooth device, such as `BTHENUM\DEV_0123456789AB\...` or `...&0&0123456789AB_C00000000`.
fn address(node: &str) -> Option<u64> {
    let n = node.to_ascii_uppercase();
    if !n.starts_with("BTH") {
        return None;
    }
    let hex = |s: &str| s.get(..12).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|h| u64::from_str_radix(h, 16).ok());
    let after = n.split_once("\\DEV_").and_then(|p| hex(p.1)).or_else(|| {
        let (before, _) = n.rsplit_once("_C")?;
        let (_, last) = before.rsplit_once('&')?;
        if last.len() == 12 { hex(last) } else { None }
    });
    after.filter(|a| *a != 0)
}

/// The service in such a name: `BTHENUM\{0000110b-0000-1000-8000-00805f9b34fb}_VID...`.
fn service(node: &str) -> Option<u128> {
    let g = node.get(..8).filter(|b| b.eq_ignore_ascii_case("BTHENUM\\")).and_then(|_| node[8..].strip_prefix('{'))?.split_once('}')?.0;
    let hex: String = g.split('-').collect();
    (g.len() == 36 && hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u128::from_str_radix(&hex, 16).ok()).flatten()
}

/// Maker and product in such a name: `..._VID&0001004C_PID&2014\...`.
fn product(node: &str) -> Option<(u16, u16, u16)> {
    let n = node.to_ascii_uppercase();
    let hex = |s: &str| s.get(..4).and_then(|h| u16::from_str_radix(h, 16).ok());
    let v = n.split_once("VID&")?.1;
    let p = n.split_once("PID&")?.1;
    Some((hex(v)?, hex(v.get(4..)?)?, hex(p)?))
}

#[cfg(not(alone))]
pub use ask::{Com, blue_all, id, look, there};

#[cfg(not(alone))]
mod ask {
    use super::{Output, address, kind, product, service};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{DEVICE_STATE, DEVICE_STATE_ACTIVE, DEVICE_STATE_UNPLUGGED, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGM_READ};
    use windows::Win32::System::Variant::VT_UI4;
    use windows_core::{GUID, HSTRING};
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_PropertyW, CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS};
    use windows_sys::Win32::Foundation::DEVPROPKEY;

    const fn key(a: u128, pid: u32) -> DEVPROPKEY {
        DEVPROPKEY { fmtid: windows_sys::core::GUID::from_u128(a), pid }
    }
    /// How the output looks, among the properties of sound.
    const FORM: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 0 };
    const DEVICE: u128 = 0xa45c254e_df1c_4efd_8020_67d146a850e0;
    const NAME: DEVPROPKEY = key(DEVICE, 14);
    const PARENT: DEVPROPKEY = key(0x4340a6c5_93fa_4706_972c_7b648008a5a7, 8);
    /// The same for everything that is one thing in the hand.
    const THING: DEVPROPKEY = key(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c, 2);
    const CLASS: DEVPROPKEY = key(0x2bd67d8b_8beb_48d5_87e0_6cda3428040a, 10);
    const BATTERY: DEVPROPKEY = key(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5, 2);
    /// Everything that is built in belongs to this one.
    const THIS_PC: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255];

    /// Windows' own parts can be used on this thread while this lives.
    pub struct Com(bool);

    impl Com {
        pub fn new() -> Com {
            Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn all() -> Option<IMMDeviceEnumerator> {
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() }
    }

    fn named(d: IMMDevice) -> Option<(IMMDevice, String)> {
        unsafe {
            let p = d.GetId().ok()?;
            let id = p.to_string().ok();
            CoTaskMemFree(Some(p.0.cast()));
            Some((d, id?))
        }
    }

    fn output() -> Option<(IMMDevice, String)> {
        named(unsafe { all()?.GetDefaultAudioEndpoint(eRender, eConsole).ok()? })
    }

    /// Whether this output can play now: plugged in, or connected.
    pub fn there(id: &str) -> bool {
        // The sound's own threads don't have Windows' parts ready.
        let _com = Com::new();
        all().and_then(|a| unsafe { a.GetDevice(&HSTRING::from(id)).ok()?.GetState().ok() }) == Some(DEVICE_STATE_ACTIVE)
    }

    /// Every paired Bluetooth output, and whether it is connected.
    pub fn blue_all() -> Vec<(Output, bool)> {
        let on = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0);
        let Some(list) = all().and_then(|a| unsafe { a.EnumAudioEndpoints(eRender, on).ok() }) else { return Vec::new() };
        let n = unsafe { list.GetCount() }.unwrap_or(0).min(64);
        (0..n).filter_map(|i| {
            let (d, id) = named(unsafe { list.Item(i).ok()? })?;
            let on = unsafe { d.GetState() } == Ok(DEVICE_STATE_ACTIVE);
            about(d, id, true).map(|o| (o, on))
        }).collect()
    }

    /// Which output it is now. Quick.
    pub fn id() -> Option<String> {
        output().map(|o| o.1)
    }

    fn form(d: &IMMDevice) -> Option<u32> {
        unsafe {
            let v = d.OpenPropertyStore(STGM_READ).ok()?.GetValue(&FORM).ok()?;
            let v = &v.Anonymous.Anonymous;
            (v.vt == VT_UI4).then(|| v.Anonymous.ulVal)
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn text(b: &[u8]) -> String {
        let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        String::from_utf16_lossy(&w)
    }

    /// A device in Windows' tree of devices.
    fn node(id: &str) -> Option<u32> {
        let mut n = 0;
        (unsafe { CM_Locate_DevNodeW(&mut n, wide(id).as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } == CR_SUCCESS).then_some(n)
    }

    fn property(node: u32, key: &DEVPROPKEY) -> Option<Vec<u8>> {
        let (mut b, mut n, mut kind) = (vec![0u8; 1024], 1024, 0);
        let r = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, b.as_mut_ptr(), &mut n, 0) };
        (r == CR_SUCCESS && n > 0).then(|| {
            b.truncate(n as usize);
            b
        })
    }

    fn number(b: Vec<u8>) -> Option<u32> {
        (b.len() <= 4).then(|| b.iter().rev().fold(0, |n, x| n << 8 | *x as u32))
    }

    /// The names of all devices on this bus that are there.
    fn on_bus(bus: &str) -> Vec<String> {
        let (bus, mut n) = (wide(bus), 0);
        let how = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
        unsafe {
            if CM_Get_Device_ID_List_SizeW(&mut n, bus.as_ptr(), how) != CR_SUCCESS || n > 1 << 20 {
                return Vec::new();
            }
            // One that comes in between needs room too.
            let mut b = vec![0u16; n as usize + 2048];
            if CM_Get_Device_ID_ListW(bus.as_ptr(), b.as_mut_ptr(), b.len() as u32, how) != CR_SUCCESS {
                return Vec::new();
            }
            b.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
        }
    }

    /// Everything Windows has about the output it plays to.
    pub fn look() -> Option<Output> {
        let (device, id) = output()?;
        about(device, id, false)
    }

    /// `only`: nothing but Bluetooth is wanted.
    fn about(device: IMMDevice, id: String, only: bool) -> Option<Output> {
        let end = node(&format!("SWD\\MMDEVAPI\\{id}"));
        let of = |k: &DEVPROPKEY| property(end?, k);
        let parent = of(&PARENT).map(|b| text(&b)).unwrap_or_default();
        let bus = parent.split('\\').next().unwrap_or_default();
        let mut o = Output { id, kind: kind(form(&device), bus, None, ""), name: of(&NAME).map(|b| text(&b)).unwrap_or_default(), address: None, services: Vec::new(), product: None, battery: None };
        if bus.to_ascii_uppercase().starts_with("BTH") {
            blue(&mut o, &parent, of(&THING), form(&device), bus);
        } else if only {
            return None;
        }
        o.name = crate::together::clean(&o.name, 60);
        Some(o)
    }

    /// The Bluetooth device behind an output: its parts all belong to the same thing.
    fn blue(o: &mut Output, parent: &str, thing: Option<Vec<u8>>, form: Option<u32>, bus: &str) {
        o.address = address(parent);
        let thing = thing.filter(|t| t[..] != THIS_PC);
        let mut class = None;
        for name in ["BTHENUM", "BTHLE", "BTHLEDEVICE", "BTHHFENUM"].iter().flat_map(|b| on_bus(b)) {
            let Some(n) = node(&name) else { continue };
            let at = address(&name);
            let mine = (at.is_some() && at == o.address) || (thing.is_some() && property(n, &THING) == thing);
            if !mine {
                continue;
            }
            o.address = o.address.or(at);
            o.battery = o.battery.or_else(|| property(n, &BATTERY).and_then(number).filter(|p| *p <= 100).map(|p| p as u8));
            o.product = o.product.or_else(|| product(&name));
            if let Some(s) = service(&name).filter(|s| !o.services.contains(s) && o.services.len() < 64) {
                o.services.push(s);
            }
            if name.to_ascii_uppercase().contains("\\DEV_") {
                class = class.or_else(|| property(n, &CLASS).and_then(number));
                // The name the earphones have, without "Headphones (...)" around it.
                if let Some(t) = property(n, &NAME).map(|b| text(&b)).filter(|t| !t.trim().is_empty()) {
                    o.name = t;
                }
            }
        }
        o.kind = kind(form, bus, class, &o.name);
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Asks what this PC plays to now. Plays nothing. cargo test live_output -- --ignored --nocapture
        #[test]
        #[ignore]
        fn live_output() {
            let _com = Com::new();
            let from = std::time::Instant::now();
            let o = look().expect("no output");
            println!("{:?}, \"{}\", Bluetooth: {}, battery: {:?}, {} ms", o.kind, o.name, o.address.is_some(), o.battery, from.elapsed().as_millis());
            assert_eq!(id(), Some(o.id));
            // What is paired is found by the thing it belongs to. Without addresses or names.
            for name in on_bus("BTHENUM").iter().filter(|n| n.to_ascii_uppercase().contains("\\DEV_")) {
                let mut o = Output { id: String::new(), kind: super::super::Kind::Wireless, name: String::new(), address: None, services: Vec::new(), product: None, battery: None };
                blue(&mut o, "BTHHFENUM\\X", property(node(name).unwrap(), &THING), Some(5), "BTHHFENUM");
                println!("paired: {:?}, found: {}, {} services, battery {:?}", o.kind, o.address == address(name), o.services.len(), o.battery);
                assert!(o.address.is_some() && o.address == address(name));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_comes_from_the_form_and_the_bus() {
        for (form, bus, want) in [
            (Some(1), "HDAUDIO", Kind::Speakers),
            (Some(3), "HDAUDIO", Kind::Wired),
            (Some(5), "HDAUDIO", Kind::Wired),
            (Some(8), "HDAUDIO", Kind::Speakers),
            (Some(9), "HDAUDIO", Kind::Screen),
            (Some(9), "USB", Kind::Screen),
            (Some(1), "USB", Kind::Usb),
            (Some(3), "usb", Kind::Usb),
            (Some(3), "BTHENUM", Kind::Wireless),
            (Some(5), "BTHHFENUM", Kind::Wireless),
            (Some(1), "BTHENUM", Kind::Speakers),
            (Some(2), "HDAUDIO", Kind::Speakers),
            (None, "USB", Kind::Usb),
            (None, "", Kind::Other),
            (None, "HDAUDIO", Kind::Other),
            (Some(0), "HDAUDIO", Kind::Other),
            (Some(10), "HDAUDIO", Kind::Other),
            (Some(77), "HDAUDIO", Kind::Other),
            (Some(1), "ROOT", Kind::Other),
            (Some(3), "swd", Kind::Other),
        ] {
            assert_eq!(kind(form, bus, None, "x"), want, "{form:?} {bus}");
        }
    }

    #[test]
    fn a_bluetooth_device_says_itself_what_it_is() {
        let class = |minor: u32| Some(0x240000 | 4 << 8 | minor << 2);
        assert_eq!(kind(Some(3), "BTHENUM", class(5), "x"), Kind::Speakers);
        assert_eq!(kind(Some(1), "BTHENUM", class(6), "x"), Kind::Wireless);
        assert_eq!(kind(Some(1), "BTHENUM", class(1), "CMF Buds Pro 2"), Kind::Buds);
        // A phone's class says nothing about it.
        assert_eq!(kind(Some(3), "BTHENUM", Some(2 << 8 | 5 << 2), "x"), Kind::Wireless);
        for (name, case) in [("Somebody's AirPods Pro", true), ("AirPods Max", false), ("Galaxy Buds3", true), ("WH-1000XM5", false), ("", false)] {
            assert_eq!(in_a_case(name), case, "{name}");
        }
    }

    #[test]
    fn address_service_and_maker_are_in_the_names() {
        let a = r"BTHENUM\{0000110b-0000-1000-8000-00805f9b34fb}_VID&0001004C_PID&2014\8&293008AE&0&0123456789AB_C00000000";
        assert_eq!(address(a), Some(0x0123456789ab));
        assert_eq!(service(a), Some(0x0000110b_0000_1000_8000_00805f9b34fb));
        assert_eq!(product(a), Some((1, 0x004c, 0x2014)));
        let b = r"BTHENUM\DEV_0123456789AB\8&293008AE&0&BLUETOOTHDEVICE_0123456789AB";
        assert_eq!((address(b), service(b), product(b)), (Some(0x0123456789ab), None, None));
        assert_eq!(address(r"BTHLE\DEV_0123456789ab\7&1&0&0123456789ab"), Some(0x0123456789ab));
        // No address in these: another number must not be taken for one.
        for n in [r"BTHHFENUM\BTHHFPAUDIO\9&15DD8C80&0&97", r"HDAUDIO\DEV_0123456789AB", r"BTHENUM\DEV_000000000000\1", r"BTHENUM\DEV_01234", r"BTHENUM\DEV_é12345678901", "", "BTHENUM\\", "BTHENUM\\{", "BTHENUM\\{1}", "BTHéé_C"] {
            assert_eq!((address(n), service(n), product(n)), (None, None, None), "{n}");
        }
    }

    #[test]
    fn airpods_are_known_by_their_maker_too() {
        let o = |name: &str, product| Output { id: String::new(), kind: Kind::Buds, name: name.into(), address: Some(1), services: vec![], product, battery: None };
        assert!(o("My AirPods", None).airpods() && o("Renamed", Some((1, 0x4c, 0x2014))).airpods());
        // 4C among the makers of USB is somebody else.
        assert!(!o("Renamed", Some((2, 0x4c, 1))).airpods() && !o("Buds", None).airpods());
    }
}
