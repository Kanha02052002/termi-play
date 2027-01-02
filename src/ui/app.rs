//! Everything the screen knows and every rule about keys and clicks. It never touches the network or the sound device:
//! it asks for things through `Cmd` and hears back through `Event`, so all of it can be tested.
use super::paint::{cut, width};
use super::theme::{self, THEMES};
use super::vis::{self, BANDS};
mod apple;
pub mod buds;
mod outputs;
mod hearing;
mod mend;
mod pages;
pub mod together;
mod practice;
mod focus;
use crate::bring;
pub mod tube;
mod describe;
mod mix;
mod even;
pub mod follow;
pub mod offline;
mod scrobble;
pub mod smart;
pub mod podcast;
use crate::explore;
use crate::history::{self, History};
use crate::link;
use crate::local;
use crate::lyrics::Lyrics;
use crate::playlist::{Format, Playlist, Playlists};
use crate::spatial::{KINDS, Kind, Motion, SPOTS, Surround};
use crate::dsp::{BandWidth, Equalizer, MAX_VOLUME, PRESETS, Parts};
use crate::model::{List, Service, Track, clock};
use crate::queue::{Pick, Queue, Repeat, Undone};
use crate::save;
use crate::skip::Part;
use crate::store::{Library, Session, Settings};
use crate::youtube::{self, Login};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
pub use pages::{busy, track_of};
pub use hearing::{Hear, HearJob};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Enter,
    Esc,
    Tab,
    BackTab,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Delete,
    Backspace,
}

/// What a click does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Key(Key),
    Pick(usize, usize),
    Start(usize, usize),
    Button(usize, usize),
    Step(usize, i32),
    Slide(usize),
    Focus(usize),
    Search,
    Seek,
    Volume,
    Cancel,
    Move(isize),
    /// A place on the map of the room: line, and lines in all.
    Map(u8, u8),
    Page(Page),
    /// A line of the lyrics.
    Line(usize),
    /// The switch over the songs of a list.
    Offline,
}

#[derive(Clone, PartialEq, Debug)]
pub enum ListId {
    Saved,
    /// A playlist made here; its songs may come from both services.
    Own(u64),
    Spotify(String),
    YouTube(String),
    /// All music in the user's folders.
    Local,
    Downloads,
    /// A public list, "apple:us/album/1", or one of the user's library, "apple:me/p.1".
    Apple(String),
    /// A playlist made here that fills itself by rules.
    Smart(u64),
}

impl ListId {
    pub fn key(&self) -> String {
        match self {
            ListId::Saved => "saved".into(),
            ListId::Local => "local".into(),
            ListId::Downloads => "downloads".into(),
            ListId::Own(n) => format!("own:{n}"),
            ListId::Smart(n) => format!("smart:{n}"),
            ListId::Spotify(s) | ListId::YouTube(s) | ListId::Apple(s) => s.clone(),
        }
    }
}

/// Something the rest of the program should do.
#[derive(Clone, PartialEq, Debug)]
pub enum Cmd {
    /// A service's own home page; the songs are for what goes with them.
    Front(Service, Vec<Track>),
    /// Get this song ready and play it from `at`. `Started` or `Failed` answers.
    Start(Track, f64),
    Cancel,
    Prepare(Track),
    Seek(f64),
    Pause(bool),
    Volume(u16),
    Equalizer,
    /// A few songs at once, while the full search is still to come.
    Hint(u64, String),
    Search(u64, String),
    /// A search is about to be typed.
    Warm,
    Load(ListId),
    Cover(Track),
    SignIn(Service, Option<Login>),
    SignOut(Service),
    Save,
    Surround,
    Karaoke,
    /// Keep the playlists made here.
    SaveLists,
    Export(Playlist, Format),
    /// Read a playlist from a file.
    Import(PathBuf),
    /// Make a playlist of these Spotify songs; those without a title are looked up. Also how many links were left out.
    Links(Vec<Track>, usize),
    /// Find this playlist's songs on the other service.
    Carry(Playlist, Service),
    /// Save this playlist to the account on this service.
    Upload(Playlist, Service),
    /// Stop the work on a playlist.
    StopWork,
    Link(Service, link::App),
    Unlink(Service),
    Page(Service),
    /// What is new, or the songs of a mood.
    Explore(Option<String>),
    Lyrics(Track),
    /// Which parts of this video aren't music.
    Parts(Track),
    Similar(Track),
    /// The next song fades in over so many seconds.
    Fade(f32),
    Download(u64, Track, String),
    StopDownload(u64),
    /// Find these Spotify songs on YouTube, to save them.
    Versions(Vec<Track>, String),
    /// Find the songs of this playlist that no longer play.
    /// The number comes back with the answer. With an earlier result, go on from there.
    Repair(u64, Playlist, Option<crate::repair::Found>),
    /// Find the best copy of this song.
    Best(Track),
    /// Look through the music folders.
    Scan,
    /// Files and folders dropped on the window.
    Dropped(Vec<PathBuf>),
    SaveHistory,
    SaveDownloads,
    /// Something about the room with this number.
    Together(u32, crate::together::Order),
    /// The hearing profile changed.
    Hearing,
    /// Get the speakers ready for the tones.
    HearingTest,
    /// Start, end or let go a repeated part, here.
    Mark(crate::practice::Mark),
    /// Speed in percent, pitch in half steps.
    Pace(i32, i32),
    /// A part that is repeated again after a room, in seconds.
    Part(f64, Option<f64>),
    /// A little faster or slower than that, to stay beside the room. 1 is normal.
    Fine(f64),
    /// Nothing plays or gets ready any more.
    Stop,
    /// A page of all of YouTube, or what comes after this key.
    Tube(u64, crate::tube::What, Option<String>),
    /// Choose from these songs of the user by a description.
    Describe(String, Vec<Track>),
    /// Listen to the songs on this PC that aren't known yet.
    Learn,
    /// Let this song come in on a beat near the end of the playing one; the change takes about so many seconds.
    Mix(Track, f32),
    Unmix,
    /// A song that came in beat on beat has its own tempo from now on.
    Steady,
    /// Even loudness was switched.
    Even,
    /// Followed artists: their file, and questions about them.
    Follow(crate::follow::Order),
    Offline(crate::keep::Order),
    /// Sending what was played.
    Scrobble(crate::scrobble::Order),
    /// Something about podcasts.
    Pod(crate::podcast::Order),
    /// Something about the headphones.
    Buds(crate::buds::link::Order),
    /// Paired headphones: which there are, and connecting one.
    Near(crate::buds::near::Order),
    /// The switches of what happens by itself around headphones.
    Habits,
}

#[derive(Clone, Debug)]
pub enum Account {
    Out,
    Busy,
    In(String),
    Failed(String),
}

pub enum Event {
    Started(Track),
    /// Song, reason, and whether it will never work.
    Failed(Track, String, bool),
    Prepared(Track),
    Ended,
    Hint(u64, Vec<Track>),
    Found(u64, Service, Result<Vec<Track>, String>),
    Loaded(ListId, Result<List, String>),
    Shelves(Service, Result<Vec<(ListId, String)>, String>),
    Account(Service, Account),
    Cover(Track, u32),
    Say(String, bool),
    /// How far the work on a playlist is; None when it is over.
    Work(Option<String>),
    /// A playlist that was read or carried over, and how many songs weren't found.
    NewList(String, Vec<Track>, usize),
    /// Playlists from copied links or from Spotify's files.
    Brought(bring::Brought),
    Linked(Service, Result<(), String>),
    /// The service ended this link.
    LinkEnded(Service),
    Explore(Option<String>, Result<Vec<explore::Shelf>, String>),
    /// A service's own home page.
    Front(Service, Result<Vec<explore::Shelf>, String>),
    Moods(Vec<explore::Mood>),
    Lyrics(Track, Result<Lyrics, String>),
    Parts(Track, Vec<Part>),
    Similar(Track, Result<Vec<Track>, String>),
    Download(u64, save::State),
    /// YouTube's versions of Spotify songs, for which list, and how many weren't found.
    Versions(Vec<Track>, String, usize),
    Repaired(u64, crate::repair::Found),
    /// Copies of this song, best first.
    Best(Track, Result<crate::repair::Copies, String>),
    /// Songs found so far in the music folders, then all of them.
    Scanned(usize),
    Music(Vec<local::Song>),
    /// Songs from outside, with a name for them, and whether they should play at once.
    Bring(String, Vec<Track>, bool),
    Together(u32, crate::together::News),
    Described(Box<crate::mood::words::Answer>),
    /// The colours of a song's cover.
    Tones(Track, super::ambient::Tones),
    /// Whether a login for Apple Music lies on this PC.
    AppleKept(bool),
    AppleForgot(Result<(), String>),
    Tube(u64, Result<crate::tube::Answer, String>),
    /// The next song comes in by itself at this second, or doesn't.
    Mixing(Track, Option<f64>),
    /// It has.
    Mixed(Track),
    Follow(crate::follow::News),
    Offline(Box<crate::keep::News>),
    Scrobble(crate::scrobble::News),
    Pod(crate::podcast::News),
    /// The output, its batteries and its switches.
    Buds(crate::buds::link::News),
    Near(crate::buds::near::News),
}

/// The pages of the middle pane.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Home,
    Playlists,
    Explore,
    YouTube,
    Spotify,
    Podcasts,
    Pc,
    Played,
    Settings,
}

impl Page {
    /// The service whose own home page this is.
    pub fn service(self) -> Option<Service> {
        match self {
            Page::YouTube => Some(Service::YouTube),
            Page::Spotify => Some(Service::Spotify),
            _ => None,
        }
    }
}

/// Every page with its name, and a short one for narrow windows.
pub const PAGES: [(Page, &str, &str); 9] = [(Page::Home, "Home", "Home"), (Page::Playlists, "Playlists", "Lists"), (Page::Explore, "Explore", "New"), (Page::YouTube, "YouTube", "YT"), (Page::Spotify, "Spotify", "SP"), (Page::Podcasts, "Podcasts", "Pods"), (Page::Pc, "This PC", "PC"), (Page::Played, "Played", "Past"), (Page::Settings, "Settings", "Set")];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SetRow {
    Fade,
    Switch,
    Endless,
    Skip,
    Lyrics,
    Singer,
    Dir,
    Name,
    Folders,
    Tags,
    Cover,
    Words,
    AtOnce,
    Exists,
    PlaySaved,
    Density,
    Effects,
    Turns,
    Ambient,
    Speed,
    Pitch,
    Loop,
    Focus(crate::focus::Length),
    Listen,
    Beat,
    Even,
    /// Pause when an earphone is taken out; when the headphones are gone; a volume for each output.
    EarOut,
    Gone,
    Apart,
    Battery,
    Metered,
    Smart(smart::SmartRow),
    /// The speed of the podcast that is open.
    Talk,
}

/// A song held by the mouse.
pub struct Carry {
    pub track: Track,
    from: From,
    pub x: usize,
    pub y: usize,
    /// The mouse has moved, so this is no click.
    pub moved: bool,
    pub over: Option<Target>,
}

/// Where a song would go if the mouse let go of it now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    /// Before this added song, or at the end of them.
    Queue(usize),
    Own(u64),
    Place(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Page(Page),
    List,
    Lyrics,
    Search,
    Help,
    Themes,
    Visualizers,
    Accounts,
    Equalizer,
    Surround,
    /// Which playlist the chosen song goes into.
    AddTo,
    /// Which playlist to copy songs from.
    Reuse,
    /// What to do with the open playlist.
    Manage,
    Link(Service),
    Together,
    /// Choose songs by a description.
    Describe,
    /// Songs of a playlist that no longer play, with what can take their place.
    Broken,
    /// The copies of a song, best first.
    Best,
    Hearing,
    /// Speed, pitch and a repeated part.
    Practice,
    /// Work and breaks in turns.
    Focus,
    /// The followed artists.
    Artists,
    /// Which artist is meant.
    Which,
    /// Keep a list offline.
    Offline,
    OfflineTitles,
    /// Sending what was played.
    Scrobble,
    /// The rules of a smart playlist.
    Smart(smart::View),
    /// The headphones or speakers that play now.
    Buds,
}

/// What the line at the top asks for when it isn't a search.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    Cookies,
    NewList,
    Rename,
    Import,
    Folder,
    SaveDir,
    SaveName,
    ClientId(Service),
    ClientSecret,
    Tube,
    RoomCode,
    RoomAddress,
    RoomName,
    Describe,
    Artist,
    ScrobbleToken,
    ScrobbleKey,
    ScrobbleSecret,
    Smart(smart::Words),
    Podcast,
}

impl Ask {
    /// What the empty line says.
    pub fn hint(self) -> &'static str {
        match self {
            Ask::Cookies => "Path of your cookies file, then enter",
            Ask::NewList => "Name of the new playlist, then enter",
            Ask::Rename => "New name of this playlist, then enter",
            Ask::Import => "Path of a .zip, .json, .m3u8, .csv, .txt or .xml file, then enter",
            Ask::Folder => "Path of a folder with music, then enter",
            Ask::SaveDir => "Path of the folder for downloads, then enter",
            Ask::SaveName => "File name, made of {artist} {title} {list}, then enter",
            Ask::ClientId(_) => "Paste the Client ID, then enter",
            Ask::ClientSecret => "Paste the client secret, then enter",
            Ask::Tube => "Search all of YouTube, then enter",
            Ask::RoomCode => "The code of the room, then enter",
            Ask::RoomAddress => "The address the room shows, then enter",
            Ask::RoomName => "The name the others see, then enter",
            Ask::Describe => "For example: calm, no singing, 2 hours",
            Ask::Artist => "Name of an artist, then enter",
            Ask::ScrobbleToken => "Paste the token, then enter",
            Ask::ScrobbleKey => "Paste the API key, then enter",
            Ask::ScrobbleSecret => "Paste the shared secret, then enter",
            Ask::Smart(w) => w.hint(),
            Ask::Podcast => "Name of a podcast, or the address of its feed, then enter",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SurRow {
    Kind(usize),
    Map,
    Spot,
    Motion,
    Amount,
    Turn,
    Distance,
    Echo,
    Tone,
    Bass,
    Speakers,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Sleep {
    At(f64),
    AfterSong,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Typing {
    No,
    Search,
    Line(Ask),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum EqRow {
    On,
    Preset,
    Band(usize),
    Preamp,
    Headroom,
    BandWidth,
    Width,
    Balance,
    Limiter,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Job {
    OpenLink,
    AllSongs,
    ResetEq,
    AddLink,
    SpotifyIn,
    SpotifyOut,
    YouTubeIn,
    YouTubeFile,
    YouTubeOut,
    Density,
    NewList,
    ImportList,
    Into(u64),
    /// A new playlist with the songs of Up next.
    FromQueue,
    /// Choose a playlist to copy from: into this playlist, or into a new one.
    ReuseFor(Option<u64>),
    /// Copy from this shelf.
    Reuse(usize),
    /// The accounts, from the group of a service.
    SignIn(usize),
    /// Copy the open list.
    CopyList,
    /// Put every song of the open list into another playlist.
    PutAll,
    Rename,
    Export(Format),
    Carry(Service),
    Upload(Service),
    DeleteList,
    Repair,
    ShowBroken,
    GoOn,
    SwapAll,
    SwapOne(usize),
    KeepAll,
    UseCopy(usize),
    StopWork,
    LinkPage(Service),
    LinkId(Service),
    Unlink(Service),
    Linking(Service),
    Go(Page),
    /// The same as pressing this key.
    Press(char),
    Mood(usize),
    AllExplore,
    /// Ask for Explore once more.
    Again,
    Folder,
    DropFolder(usize),
    Rescan,
    ClearPlayed,
    SaveList,
    KeepList,
    StopSaving,
    ClearDone,
    AppleIn,
    AppleOut,
    Together(together::Near),
    Hearing(HearJob),
    Focus(focus::FocusJob),
    Tube(tube::TubeJob),
    Described(Wanted),
    Follow(follow::FollowJob),
    Offline(offline::OfflineJob),
    Scrobble(scrobble::ScrobbleJob),
    Smart(smart::SmartJob),
    Pod(podcast::PodJob),
    Buds(buds::BudsJob),
}

/// What to do with a description.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wanted {
    New,
    Change,
    Example(usize),
    Play,
    Add,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum From {
    List(usize),
    Found,
    Return,
    Added(u64),
    Upcoming(u32),
    Recent(usize),
    Most(usize),
    /// A song from Explore: shelf and place in it.
    Shelf(usize, usize),
    /// A video on the page of all of YouTube.
    Tube(usize),
    /// A song that a description found.
    Described(usize),
    /// A new song of a followed artist.
    News(usize),
    /// An episode of the open podcast, and one that was begun.
    Episode(usize),
    Going(usize),
}

pub enum Row<'a> {
    Blank,
    Head(String, String),
    Service(Service, String),
    Note(String),
    Warn(String),
    Song(&'a Track, From),
    Shelf(usize),
    /// A group of playlists that folds: made here, Spotify, YouTube.
    Fold(usize),
    Do(Job, String, Option<Service>),
    Theme(usize),
    Vis(usize),
    Eq(EqRow),
    Sur(SurRow),
    Logo,
    Find,
    /// A list from Explore: shelf and place in it.
    Open(usize, usize),
    Set(SetRow),
    Save(usize),
    Keys([(&'static str, &'static str); 2]),
    /// Service picture row 0 to 2 (3 is Apple Music's), name, state.
    Account(Option<Service>, String, String),
    Tube(tube::TubeRow),
    Follow(follow::FollowRow),
}

impl Row<'_> {
    pub fn can(&self) -> bool {
        matches!(self, Row::Song(..) | Row::Shelf(_) | Row::Fold(_) | Row::Do(..) | Row::Theme(_) | Row::Vis(_) | Row::Eq(_) | Row::Sur(_) | Row::Find | Row::Open(..) | Row::Set(_) | Row::Save(_) | Row::Tube(_) | Row::Follow(_))
    }
}

/// What a row is about, to find it again when the rows around it change.
#[derive(Clone, PartialEq, Debug)]
pub enum Same {
    Song(Service, Arc<str>, u64),
    Job(Job),
    Other(usize),
    Shelf(String),
    Fold(usize),
}

pub struct Pending {
    pub track: Track,
    /// None plays the current song again.
    pick: Option<Pick>,
    at: f64,
    pub hold: bool,
    pub since: f64,
    auto: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ready {
    Working,
    Yes,
    No,
}

struct Under {
    mode: Mode,
    focus: usize,
    sel: usize,
    off: usize,
}

enum Step {
    /// The step of the queue with this number. The queue keeps fewer of them, so it may be gone.
    Queue(u64),
    /// Songs that were put into this playlist together.
    Put(u64, Vec<Track>),
    Equalizer(Equalizer),
    List(usize, Playlist),
    Song(u64, usize, Track),
    /// Playlists that were made, and songs that came into others, all at once.
    Brought(Vec<u64>, Vec<(u64, Vec<Track>)>),
    /// Songs that gave way to other copies.
    Swap(mend::Home, Vec<crate::repair::Change>),
    /// An artist that was followed, and one that no longer is.
    Followed(String),
    Unfollowed(Box<crate::follow::Artist>),
    /// A smart playlist as it was, and its place.
    Smart(usize, crate::smart::Smart),
    /// A rule that was taken out of the smart playlist with this number, and its place.
    Rule(u64, usize, crate::smart::Rule),
}

/// The list that is copied, where to, and the songs that go in with it.
struct Copying {
    id: ListId,
    name: String,
    to: Option<u64>,
    more: Vec<Track>,
}

pub struct Shelf {
    pub id: ListId,
    pub name: String,
    pub service: Option<Service>,
    /// Opened from Explore, and not kept in the library.
    pub guest: bool,
}

impl Shelf {
    /// A playlist whose songs can be copied into another one.
    fn reusable(&self) -> bool {
        !self.guest && !matches!(self.id, ListId::Downloads | ListId::Local | ListId::Smart(_))
    }
}

#[derive(Default)]
pub struct Found {
    pub songs: Option<Result<Vec<Track>, String>>,
    /// These are the quick first answers.
    hint: bool,
}

/// Milliseconds without typing before the quick answers and the full search are asked for.
pub const HINT_WAIT: f64 = 90.0;
pub const SEARCH_WAIT: f64 = 300.0;
/// How long the cursor stays on a song before its audio is looked up: in search results, and in lists.
const REST: [f64; 2] = [200.0, 700.0];
/// Lines the map of the room takes.
pub const MAP: usize = 11;
const NOTE_MS: f64 = 6000.0;
const COVER_NONE: (u32, u32, f64) = (0, 0, -9999.0);

pub struct App {
    pub w: usize,
    pub h: usize,
    pub focus: usize,
    pub mode: Mode,
    stack: Vec<Under>,
    /// The selected row in each pane, and the first line shown.
    pub sel: [usize; 3],
    pub off: [usize; 3],
    pub glide: [f32; 3],
    /// What the search goes back to.
    place: Option<(usize, usize, usize, Mode)>,

    pub queue: Queue,
    pub shelves: Vec<Shelf>,
    pub open: usize,
    pub list: Arc<List>,
    pub loading: Option<ListId>,
    pub load_error: Option<String>,
    pub all: bool,
    pub library: Library,

    pub typing: Typing,
    pub text: String,
    pub path: String,
    /// The next letter replaces the text.
    pub fresh: bool,
    asked: Option<f64>,
    hinted: bool,
    /// The song under the cursor, and since when.
    rest: Option<(Track, f64)>,
    seq: u64,
    pub found: [Found; 2],
    want: bool,

    pub pending: Option<Pending>,
    pub prep: Option<(Track, Ready)>,
    /// The player holds the current song; false after a restart, until it plays.
    loaded: bool,
    pub paused: bool,
    pub ended: bool,
    pub at: f64,
    pub failed: HashSet<Arc<str>>,
    misses: u8,

    /// Playlists made here.
    pub own: Playlists,
    /// The song that is about to go into a playlist.
    adding: Vec<Track>,
    /// This list plays from its first song when it has loaded.
    start_all: Option<ListId>,
    /// The list whose first song is about to play. When that one doesn't work, the next is tried.
    whole: Option<Arc<List>>,
    /// The playlist that songs are copied into; None makes a new one.
    copy_to: Option<u64>,
    /// A list of a service that is on its way to be copied.
    copying: Vec<Copying>,
    /// What the work on a playlist is doing.
    pub work: Option<String>,
    mend: mend::Mend,
    pub linked: [bool; 2],
    client: String,
    /// The sound that is being placed on the map, and whether the arrow keys move it.
    pub spot: usize,
    pub placing: bool,
    /// The mouse holds a sound.
    pub dragging: bool,
    /// Seconds the surround movement has run.
    pub room_clock: f32,
    sleep: Option<Sleep>,
    /// The playing Spotify song comes from YouTube.
    pub borrowed: bool,
    /// The question for similar songs is still open.
    asking: bool,
    /// The lyrics couldn't be asked for.
    pub no_answer: bool,
    told: bool,
    /// The song that the user knows karaoke can't do much for, and whether karaoke opened the lyrics.
    karaoke_told: Option<Arc<str>>,
    karaoke_opened: bool,
    /// The song ended while the next one was still getting ready.
    over: bool,

    pub set: Settings,
    pub muted: bool,
    pub accounts: [Account; 2],
    /// Width of a cell in dots.
    pub dots: usize,
    /// How loud the playing song is at each place.
    pub energy: crate::energy::Steps,
    pub memory: u32,

    pub msg: String,
    pub bad: bool,
    ask: Option<Key>,
    undo: Vec<Step>,
    clicked: (f64, Option<Act>),
    pub quit: bool,

    // ---- pages, lyrics, downloads ----
    /// The page that lists and searches go back to, and where the cursor was on each.
    pub page: Page,
    spots: [(usize, usize); 9],
    pub explore: Option<Result<Vec<explore::Shelf>, String>>,
    /// The services' own home pages: Spotify's, YouTube's.
    pub homes: [Option<Result<Vec<explore::Shelf>, String>>; 2],
    /// Being asked for now.
    pub homing: [bool; 2],
    pub exploring: bool,
    moods: Vec<explore::Mood>,
    /// The open mood, and its lists when they are here.
    mood: Option<(usize, Option<Result<Vec<explore::Shelf>, String>>)>,
    pub history: History,
    /// The played songs as the pages show them.
    pub(super) recent: Vec<Track>,
    pub(super) most: Vec<Track>,
    /// Seconds of this song that were heard, and whether it counts as played.
    listened: f64,
    counted: bool,
    pub lyrics: Option<Lyrics>,
    /// When the lyrics were last scrolled by hand.
    read_at: f64,
    lit_was: Option<usize>,
    /// The parts of this song that aren't music.
    talk: Vec<Part>,
    /// All of them, for when the song is repeated.
    all_talk: Vec<Part>,
    /// The queue has ended, and goes on when similar songs arrive.
    more: bool,
    /// The song that already began to fade, and the one similar songs were asked for.
    faded: Option<Arc<str>>,
    asked_for: Option<Arc<str>>,
    pub items: Vec<save::Item>,
    items_n: u64,
    /// Saved songs and their files.
    pub downloads: Vec<(Track, PathBuf)>,
    pub music: Arc<Vec<local::Song>>,
    /// Songs found so far while the music folders are looked through.
    scanning: Option<usize>,
    pub carry: Option<Carry>,
    pub tube: tube::Tube,
    together: together::Together,
    /// Seconds since 1970, told by the main loop.
    pub clock: u64,
    /// Milliseconds since that second began.
    pub second: f64,
    pub cmds: Vec<Cmd>,
    /// Tempo, energy and singing of the songs that were heard.
    pub tastes: crate::mood::Moods,
    pub described: describe::Described,

    // ---- motion ----
    pub t: f64,
    pub vt: f64,
    pub theme: usize,
    pub vis: usize,
    pub wide: bool,
    fade: Option<(usize, f64)>,
    pub flash: Option<(u64, f64)>,
    pub changed: f64,
    pub view: f64,
    pub msg_at: f64,
    pub line_at: f64,
    pub vis_at: f64,
    pub trails: Vec<(usize, usize, f64)>,
    pub shown: f64,
    pub vol: f32,
    pub eq_shown: [f32; 10],
    /// Cover on show, the one before it, and when it changed.
    pub cover: (u32, u32, f64),
    pub band: [f32; BANDS],
    pub peak: [f32; BANDS],
    hold: [f32; BANDS],
    pub vu: [f32; 2],
    swing: [f32; 2],
    pub past: VecDeque<[f32; BANDS]>,
    pub past_at: f64,
    pub parts: Parts,
    glow: crate::dsp::Glow,
    /// Drum hits of the last seconds: which drum (0 kick, 1 snare, 2 hi-hat), when, and how strong, newest first.
    pub hits: VecDeque<(u8, f64, f32)>,
    /// The outline of the sound.
    pub wave: [f32; crate::dsp::WAVE],
    /// Runs faster the more the music does.
    pub travel: f64,
    pub apple: apple::Apple,
    /// The colours of the cover, and the light around the edges.
    pub ambient: super::ambient::Ambient,
    pub hear: Hear,
    pub practice: practice::Practice,
    /// The focus timer, and what it did to the music.
    rounds: focus::Rounds,
    mixing: mix::Mixing,
    pub artists: follow::Artists,
    offline: offline::Offline,
    pub scrobble: scrobble::Scrobble,
    smart: smart::Smarts,
    pub pods: podcast::Pods,
    buds: buds::Buds,
    outputs: outputs::Outputs,
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

pub fn lines(t: &str, room: usize) -> Vec<String> {
    let mut o = vec![String::new()];
    for w in t.split(' ') {
        let last = o.len() - 1;
        if !o[last].is_empty() && width(&o[last]) + 1 + width(w) > room {
            o.push(w.into());
        } else {
            if !o[last].is_empty() {
                o[last].push(' ');
            }
            o[last].push_str(w);
        }
    }
    o
}

fn slot(s: Service) -> usize {
    (s == Service::YouTube) as usize
}

impl App {
    pub fn new(set: Settings, library: Library, seed: u64) -> App {
        let theme = theme::find(&set.theme);
        let vis = vis::NAMES.iter().position(|v| v.0 == set.visualizer).unwrap_or(0);
        let mut a = App {
            w: 120,
            h: 30,
            focus: 1,
            mode: Mode::Page(Page::Home),
            stack: Vec::new(),
            sel: [0; 3],
            off: [0; 3],
            glide: [0.0; 3],
            place: None,
            queue: Queue::new(seed),
            shelves: Vec::new(),
            open: 0,
            list: Arc::new(List { from: ListId::Saved.key(), name: "Saved songs".into(), tracks: library.saved.clone() }),
            loading: None,
            load_error: None,
            all: false,
            typing: Typing::No,
            text: String::new(),
            path: String::new(),
            fresh: false,
            asked: None,
            hinted: false,
            rest: None,
            seq: 0,
            found: Default::default(),
            want: false,
            pending: None,
            prep: None,
            loaded: false,
            paused: true,
            ended: false,
            at: 0.0,
            failed: HashSet::new(),
            misses: 0,
            muted: false,
            accounts: [Account::Out, Account::Out],
            dots: 10,
            energy: [0; crate::energy::STEPS],
            memory: 0,
            msg: String::new(),
            bad: false,
            ask: None,
            undo: Vec::new(),
            clicked: (-9999.0, None),
            quit: false,
            page: Page::Home,
            spots: [(0, 0); 9],
            explore: None,
            homes: [None, None],
            homing: [false; 2],
            moods: Vec::new(),
            exploring: false,
            mood: None,
            history: History::default(),
            recent: Vec::new(),
            most: Vec::new(),
            listened: 0.0,
            counted: false,
            lyrics: None,
            read_at: -9999.0,
            lit_was: None,
            talk: Vec::new(),
            all_talk: Vec::new(),
            asking: false,
            no_answer: false,
            more: false,
            faded: None,
            asked_for: None,
            items: Vec::new(),
            items_n: 0,
            downloads: Vec::new(),
            music: Arc::default(),
            scanning: None,
            carry: None,
            tube: Default::default(),
            together: Default::default(),
            clock: 0,
            second: 0.0,
            cmds: Vec::new(),
            tastes: Default::default(),
            described: Default::default(),
            t: 0.0,
            vt: 0.0,
            theme,
            vis,
            wide: false,
            fade: None,
            flash: None,
            changed: -9999.0,
            view: 0.0,
            msg_at: -9999.0,
            line_at: 0.0,
            vis_at: -9999.0,
            trails: Vec::new(),
            shown: 0.0,
            vol: if set.volume > MAX_VOLUME { 100.0 } else { set.volume as f32 },
            eq_shown: set.equalizer.gain,
            cover: COVER_NONE,
            band: [0.0; BANDS],
            peak: [0.0; BANDS],
            hold: [0.0; BANDS],
            vu: [0.0; 2],
            swing: [0.0; 2],
            past: VecDeque::new(),
            past_at: 0.0,
            parts: Parts::default(),
            glow: Default::default(),
            hits: VecDeque::new(),
            wave: [0.0; crate::dsp::WAVE],
            travel: 0.0,
            ambient: Default::default(),
            own: Playlists::default(),
            adding: Vec::new(),
            start_all: None,
            whole: None,
            copy_to: None,
            copying: Vec::new(),
            work: None,
            mend: mend::Mend::default(),
            linked: [false; 2],
            client: String::new(),
            spot: 0,
            placing: false,
            dragging: false,
            room_clock: 0.0,
            sleep: None,
            borrowed: false,
            told: false,
            karaoke_told: None,
            karaoke_opened: false,
            over: false,
            hear: Hear::default(),
            practice: Default::default(),
            rounds: Default::default(),
            mixing: Default::default(),
            artists: Default::default(),
            offline: Default::default(),
            scrobble: Default::default(),
            smart: Default::default(),
            pods: Default::default(),
            buds: Default::default(),
            outputs: Default::default(),
            set,
            library,
            apple: Default::default(),
        };
        a.set.volume = a.set.volume.min(MAX_VOLUME);
        a.shelve(Service::Spotify, Vec::new());
        a.fix(1);
        a
    }

    /// Put back what was playing when the program closed. Nothing plays until you ask.
    pub fn restore(&mut self, s: Session) {
        self.queue.shuffle = s.shuffle;
        // A playlist starts again after its last song, until somebody chooses otherwise.
        self.queue.repeat = if !s.looped && s.repeat == Repeat::Off { Repeat::List } else { s.repeat };
        // Similar songs used to say nothing about where they are from. They go on with others instead of starting again.
        let mut context = s.context;
        if let Some(c) = context.as_mut().filter(|c| !s.looped && c.list.from.is_empty()) {
            Arc::make_mut(&mut c.list).from = crate::queue::SIMILAR.into();
        }
        self.queue.restore(s.added, context, s.now);
        self.room_restore(s.left);
        self.focus_restore(s.work);
        self.scrobble_restore(s.listen, s.left_heard);
        if let Some(t) = self.now().cloned() {
            // A song that was all but over starts again.
            self.at = if t.secs > 0 && s.at > t.secs as f64 - 5.0 { 0.0 } else { s.at.max(0.0) };
            self.pod_restored(&t);
            if t.service == Service::YouTube || !crate::spotify::remembered() {
                self.cmds.push(Cmd::Warm);
            }
            self.shown = self.at;
            self.cmds.push(Cmd::Cover(t));
        }
        self.fix(0);
    }

    pub fn session(&self) -> Session {
        self.focus_session()
    }

    pub fn now(&self) -> Option<&Track> {
        self.queue.playing()
    }

    // ---- messages ----

    pub fn say(&mut self, m: impl Into<String>) {
        self.msg = m.into();
        self.bad = false;
        self.msg_at = self.t;
    }
    pub fn warn(&mut self, m: impl Into<String>) {
        self.say(m);
        self.bad = true;
    }
    fn hush(&mut self) {
        self.msg.clear();
        self.ask = None;
    }

    // ---- layout ----

    pub fn small(&self) -> bool {
        self.w < 64 || self.h < 18
    }
    /// Panes on screen with their widths. Wide windows show three, medium ones two, narrow ones one.
    pub fn slots(&self) -> Vec<(usize, usize)> {
        let w = self.w;
        if w >= 120 {
            let (l, r) = if w >= 200 { (42, 60) } else if w >= 160 { (36, 46) } else { (31, 32) };
            let (l, r) = (if self.shut(0) { 0 } else { l + 1 }, if self.shut(2) { 0 } else { r + 1 });
            let mut o = vec![(0, l.max(1) - 1), (1, w - l - r), (2, r.max(1) - 1)];
            o.retain(|s| s.1 > 0);
            return o;
        }
        if w < 84 {
            return vec![(self.focus, w)];
        }
        let side = if self.focus == 0 || self.carry.as_ref().is_some_and(|c| c.moved) { 0 } else { 2 };
        match [side, 2 - side].into_iter().find(|p| !self.shut(*p)) {
            Some(p) => vec![(p, 36), (1, w - 37)],
            None => vec![(1, w)],
        }
    }
    /// A side that is folded away. A held song opens the queue, so it can be dropped there.
    pub fn shut(&self, p: usize) -> bool {
        p != 1 && self.w >= 84 && self.set.folded[p / 2] && !(p == 0 && self.carry.as_ref().is_some_and(|c| c.moved))
    }
    /// Fold the left (0) or right (2) side away, or open it again.
    pub fn fold(&mut self, p: usize) {
        if self.w < 84 {
            return self.say("The sides can be folded in a wider window.");
        }
        // The middle gets another width, and its long notes other rows.
        self.held(1, |a| a.set.folded[p / 2] = !a.set.folded[p / 2]);
        if self.shut(self.focus) {
            self.go(1);
        }
        self.turn();
        self.cmds.push(Cmd::Save);
    }
    pub fn width_of(&self, p: usize) -> usize {
        self.slots().iter().find(|s| s.0 == p).map_or(if self.w >= 84 { 36 } else { self.w }, |s| s.1)
    }
    /// Rows of the player block: more air when there is room.
    pub fn player_rows(&self) -> usize {
        if self.trio() { 4 } else if self.h >= 30 { 5 } else { 3 }
    }
    /// Room for three groups side by side in the player: the song, the buttons, the sound.
    pub fn trio(&self) -> bool {
        self.w >= 120
    }
    /// Where the player block starts: the line of the song's progress.
    pub fn player_top(&self) -> usize {
        self.h - self.player_rows() - if self.trio() { 2 } else { 4 }
    }
    pub fn body(&self) -> usize {
        self.player_top() - 2
    }
    pub fn stage_rows(&self) -> usize {
        if self.w < 84 { 0 } else if self.body() >= 18 { self.body() * 42 / 100 } else { 5 }
    }
    pub fn stage_seen(&self) -> bool {
        self.wide || (self.stage_rows() > 0 && self.slots().iter().any(|s| s.0 == 2))
    }
    /// Lines for rows in a pane: its title, the line above and the line below are not counted.
    pub fn lines(&self, p: usize) -> usize {
        self.body().saturating_sub(3 + if p == 2 && self.w >= 84 { self.stage_rows() } else { 0 }).max(1)
    }

    // ---- rows ----

    pub fn height(&self, r: &Row) -> usize {
        match r {
            Row::Song(..) | Row::Shelf(_) if self.set.roomy => 2,
            Row::Sur(SurRow::Map) => MAP,
            Row::Song(_, From::Tube(_) | From::Episode(_) | From::Going(_)) | Row::Tube(tube::TubeRow::Video(_)) => 2,
            Row::Logo if self.lines(1) >= 16 => 4,
            _ => 1,
        }
    }

    pub fn is_link(&self) -> bool {
        Self::linked(&self.text)
    }

    fn linked(t: &str) -> bool {
        let t = t.trim();
        crate::apple::asked(t).is_some() || crate::podcast::is_address(t) || !t.contains(' ') && (t.starts_with("https://") || t.starts_with("http://") || youtube::is_address(t) || crate::spotify::address(t).is_some() || t.starts_with("open.spotify.com/") || t.starts_with("music.apple.com/"))
    }

    /// The playlist or album in the pasted address.
    fn link(&self) -> Option<ListId> {
        youtube::list_id(&self.text).map(ListId::YouTube).or_else(|| crate::spotify::address(&self.text).filter(|u| !u.contains(":track:")).map(ListId::Spotify)).or_else(|| self.apple_link()?.list.map(ListId::Apple))
    }

    /// The service of the single song in the pasted address.
    fn link_song(&self) -> Option<Service> {
        if youtube::song_id(&self.text).is_some() { Some(Service::YouTube) } else { crate::spotify::address(&self.text).filter(|u| u.contains(":track:")).map(|_| Service::Spotify).or_else(|| self.apple_link()?.song.map(|_| Service::Apple)) }
    }

    fn matches<'a>(&'a self) -> impl Iterator<Item = (usize, &'a Track)> {
        let words: Vec<String> = self.text.to_lowercase().split_whitespace().map(String::from).collect();
        self.list.tracks.iter().enumerate().filter(move |(_, t)| {
            let own = format!("{} {}", t.title, t.artist).to_lowercase();
            words.iter().all(|w| own.contains(w.as_str()))
        })
    }

    /// The last search was typed and its answers are still on the way.
    pub fn waiting(&self) -> bool {
        let open = |s: Service| self.found[slot(s)].songs.is_none() && (s == Service::YouTube || self.spotify_in());
        if self.mode != Mode::Search || self.text.trim().is_empty() {
            return false;
        }
        if self.is_link() { self.link_song().map(|s| self.found_by(s)).is_some_and(open) } else { open(Service::YouTube) || open(Service::Spotify) }
    }

    /// Where the song of a link is looked for: without Spotify its songs come from YouTube.
    fn found_by(&self, s: Service) -> Service {
        if self.spotify_in() && s != Service::Apple { s } else { Service::YouTube }
    }

    pub fn spotify_in(&self) -> bool {
        matches!(self.accounts[0], Account::In(_))
    }

    pub fn rows(&self, p: usize) -> Vec<Row<'_>> {
        match p {
            0 => self.queue_rows(),
            // The lyrics are drawn by themselves.
            2 => Vec::new(),
            _ => self.wrap(match self.mode {
                Mode::Page(p) => self.page_rows(p),
                Mode::Lyrics => Vec::new(),
                Mode::List => self.list_rows(),
                Mode::Search => self.search_rows(),
                Mode::Help => self.help_rows(),
                Mode::Themes => {
                    let mut o = vec![Row::Do(Job::Density, format!("Song rows: {}", if self.set.roomy { "roomy" } else { "compact" }), None)];
                    for (name, of) in [("TERMIPLAY", 0), ("DARK, FROM OMARCHY", 1), ("LIGHT, FROM OMARCHY", 2)] {
                        o.extend([Row::Blank, Row::Head(name.into(), String::new())]);
                        let kind = |i: usize| if i < theme::OURS { 0 } else if THEMES[i].light() { 2 } else { 1 };
                        o.extend((0..THEMES.len()).filter(|i| kind(*i) == of).map(Row::Theme));
                    }
                    o
                }
                Mode::Visualizers => (0..vis::NAMES.len()).map(Row::Vis).collect(),
                Mode::Accounts => self.account_rows(),
                Mode::Equalizer => self.eq_rows(),
                Mode::Surround => self.surround_rows(),
                Mode::AddTo => self.add_rows(),
                Mode::Reuse => self.reuse_rows(),
                Mode::Manage => self.manage_rows(),
                Mode::Link(s) => self.link_rows(s),
                Mode::Together => self.together_rows(),
                Mode::Describe => self.describe_rows(),
                Mode::Broken => self.broken_rows(),
                Mode::Best => self.best_rows(),
                Mode::Hearing => self.hear_rows(),
                Mode::Practice => self.practice_rows(),
                Mode::Focus => self.focus_rows(),
                Mode::Artists => self.follow_rows(),
                Mode::Which => self.which_rows(),
                Mode::Offline => self.offline_rows(),
                Mode::OfflineTitles => self.offline_titles(),
                Mode::Scrobble => self.scrobble_rows(),
                Mode::Smart(v) => self.smart_rows(v),
                Mode::Buds => self.buds_rows(),
            }),
        }
    }

    /// Break long notes over several rows.
    fn wrap<'a>(&self, rows: Vec<Row<'a>>) -> Vec<Row<'a>> {
        let room = self.width_of(1) - 6;
        let long = |r: &Row| matches!(r, Row::Note(t) | Row::Warn(t) if t.len() > room);
        if !rows.iter().any(long) {
            return rows;
        }
        rows.into_iter().flat_map(|r| match r {
            Row::Note(t) => lines(&t, room).into_iter().map(Row::Note).collect(),
            Row::Warn(t) => lines(&t, room).into_iter().map(Row::Warn).collect(),
            r => vec![r],
        }).collect()
    }

    fn library_rows(&self) -> Vec<Row<'_>> {
        let mut o = vec![Row::Head("CREATE".into(), String::new()), Row::Do(Job::NewList, "New playlist".into(), None)];
        o.extend([Row::Do(Job::ReuseFor(None), "From a playlist I already have".into(), None), Row::Do(Job::FromQueue, "From the songs in Up next".into(), None)]);
        o.extend([Row::Do(Job::ImportList, "Import a playlist from a file".into(), None), Row::Do(Job::Smart(smart::SmartJob::New), "Smart playlist: it fills itself by rules".into(), None), Row::Blank]);
        o.extend([Row::Head("ON THIS PC".into(), String::new()), Row::Shelf(0)]);
        o.extend(self.shelves.iter().enumerate().filter(|(_, f)| matches!(f.id, ListId::Own(_) | ListId::Smart(_))).map(|(i, _)| Row::Shelf(i)));
        o.push(Row::Blank);
        for s in [Service::Spotify, Service::YouTube] {
            o.push(Row::Service(s, s.name().to_uppercase()));
            let n = o.len();
            o.extend(self.shelves.iter().enumerate().filter(|(_, f)| f.service == Some(s) && !f.guest).map(|(i, _)| Row::Shelf(i)));
            if o.len() == n {
                match (s, &self.accounts[slot(s)]) {
                    (_, Account::Busy) => o.push(Row::Note("  Signing in...".into())),
                    (Service::Spotify, Account::In(_)) => o.push(Row::Note("  No playlists.".into())),
                    (Service::Spotify, _) => o.push(Row::Do(Job::SpotifyIn, "Sign in".into(), None)),
                    _ => o.push(Row::Note("  Search works now.".into())),
                }
            }
            o.push(Row::Blank);
        }
        o.append(&mut self.apple_lists());
        o.push(Row::Do(Job::AddLink, "Add a link".into(), None));
        o
    }

    fn list_rows(&self) -> Vec<Row<'_>> {
        if let Some(e) = &self.load_error {
            return vec![Row::Blank, Row::Warn(e.clone())];
        }
        if self.loading.is_some() {
            return vec![Row::Blank, Row::Note("Loading songs...".into())];
        }
        if self.list.tracks.is_empty() && matches!(self.shelves[self.open].id, ListId::Own(_)) {
            let own = self.own_open().map(|p| p.id);
            return vec![
                Row::Blank,
                Row::Note("This playlist is empty. Fill it with songs from Spotify, YouTube and this PC.".into()),
                Row::Blank,
                Row::Do(Job::Press('/'), "Search for songs".into(), None),
                Row::Do(Job::ReuseFor(own), "Copy the songs of another playlist".into(), None),
                Row::Blank,
                Row::Note("On any song, press o to put it in here. Press O to rename or delete this playlist.".into()),
            ];
        }
        if self.list.tracks.is_empty() && matches!(self.shelves[self.open].id, ListId::Smart(_)) {
            return self.smart_empty();
        }
        if self.list.tracks.is_empty() && self.shelves[self.open].id == ListId::Downloads {
            return ["", "Nothing is saved yet.", "", "Press d on any YouTube song to save it to this PC.", "Press O on a playlist to save all of it."].iter().map(|s| Row::Note(s.to_string())).collect();
        }
        if self.list.tracks.is_empty() && self.shelves[self.open].id == ListId::Local {
            return ["", "No music yet.", "", "Add a folder with your music under This PC."].iter().map(|s| Row::Note(s.to_string())).collect();
        }
        if self.list.tracks.is_empty() {
            return ["", "Nothing here yet.", "", "Press / and type a song or artist. YouTube needs no account.", "Press f on any song to keep it in this list.", "Press i to sign in to Spotify or YouTube."].iter().map(|s| Row::Note(s.to_string())).collect();
        }
        self.list.tracks.iter().enumerate().map(|(i, t)| Row::Song(t, From::List(i))).collect()
    }

    fn search_rows(&self) -> Vec<Row<'_>> {
        if self.text.trim().is_empty() {
            return ["", "Type a song or artist, or paste a link from YouTube, Spotify or Apple Music."].iter().map(|s| Row::Note(s.to_string())).collect();
        }
        if let Some(Err(e)) = crate::apple::asked(&self.text) {
            return vec![Row::Warn(e.into())];
        }
        if self.is_link() {
            let (song, list) = (self.link_song(), self.link());
            let mut o = Vec::new();
            if let Some(s) = song {
                let by = self.found_by(s);
                // A song of Apple Music stays itself: where it plays from is found out when it starts.
                let apple = s == Service::Apple;
                o.push(Row::Service(if apple { s } else { by }, if apple || by == s { "SONG FROM YOUR LINK" } else { "YOUR SPOTIFY SONG ON YOUTUBE" }.into()));
                match &self.found[slot(by)].songs {
                    None => o.push(Row::Note("  Getting the song...".into())),
                    Some(Err(e)) => o.push(Row::Warn(format!("  {e}"))),
                    Some(Ok(v)) => o.extend(v.iter().map(|t| Row::Song(t, From::Found))),
                }
                o.push(Row::Blank);
            }
            if let Some(l) = list {
                let (s, what) = match &l {
                    ListId::YouTube(i) if i.starts_with("RD") && !crate::youtube::made_by_hand(i) => (Service::YouTube, "mix"),
                    ListId::YouTube(_) => (Service::YouTube, "playlist"),
                    ListId::Spotify(u) if u.contains(":album:") => (Service::Spotify, "album"),
                    ListId::Apple(u) => (Service::Apple, if u.contains("/album/") { "album" } else { "playlist" }),
                    _ => (Service::Spotify, "playlist"),
                };
                o.push(Row::Do(Job::OpenLink, if song.is_some() { format!("Open the {what} it belongs to") } else { format!("Open this {} {what}", s.name()) }, Some(s)));
            } else if song.is_none() {
                o.push(Row::Note("This link isn't a song, album or playlist from YouTube, Spotify or Apple Music.".into()));
                o.push(self.pod_link());
                o.push(Row::Note("With a short link, open it in the browser first and copy the full address.".into()));
            }
            return o;
        }
        let mut o = Vec::new();
        let here: Vec<_> = self.matches().collect();
        if !here.is_empty() {
            o.push(Row::Head(format!("IN {}", self.list.name.to_uppercase()), count(here.len(), "song")));
            o.extend(here.into_iter().map(|(i, t)| Row::Song(t, From::List(i))));
            o.push(Row::Blank);
        }
        for s in [Service::Spotify, Service::YouTube] {
            o.push(Row::Service(s, s.name().to_uppercase()));
            match &self.found[slot(s)].songs {
                _ if s == Service::Spotify && !self.spotify_in() => o.push(Row::Do(Job::SpotifyIn, "Sign in to search Spotify too".into(), None)),
                None => o.push(Row::Note(format!("  Searching {}...", s.name()))),
                Some(Err(e)) => o.push(Row::Warn(format!("  {e}"))),
                Some(Ok(v)) if v.is_empty() => o.push(Row::Note("  Nothing matches. Try fewer words.".into())),
                Some(Ok(v)) => o.extend(v.iter().map(|t| Row::Song(t, From::Found))),
            }
            o.push(Row::Blank);
        }
        o.extend(self.follow_typed_row());
        o
    }

    /// The queue, and under it the playlists. They begin at the same line while the queue is short.
    fn queue_rows(&self) -> Vec<Row<'_>> {
        const AT: usize = 13;
        let mut o = self.next_rows();
        let mut tree = self.tree_rows();
        let (used, more) = (self.offsets(&o).1, self.offsets(&tree).1);
        let gap = AT.saturating_sub(used).min(self.lines(0).saturating_sub(used + more)).max(1);
        o.extend((0..gap).map(|_| Row::Blank));
        o.append(&mut tree);
        o
    }

    /// The playlists of a group: made here, Spotify, YouTube.
    pub fn group(&self, g: usize) -> impl Iterator<Item = usize> + '_ {
        let of = [None, Some(Service::Spotify), Some(Service::YouTube), Some(Service::Apple)][g];
        // A list from a link that is still loading has no name yet.
        let ready = |f: &Shelf| !f.guest && !(f.name == "New playlist" && Some(&f.id) == self.loading.as_ref());
        self.shelves.iter().enumerate().filter(move |(_, f)| f.service == of && ready(f)).map(|(i, _)| i)
    }

    fn tree_rows(&self) -> Vec<Row<'_>> {
        let mut o = vec![Row::Head("PLAYLISTS".into(), String::new())];
        for g in 0..3 {
            o.push(Row::Fold(g));
            if self.is_closed(g) {
                continue;
            }
            o.extend(self.group(g).map(Row::Shelf));
            match g {
                0 => o.push(Row::Do(Job::NewList, "New playlist".into(), None)),
                _ => match self.accounts[g - 1] {
                    Account::In(_) => {}
                    Account::Busy => o.push(Row::Note("  Signing in...".into())),
                    _ => o.push(Row::Do(Job::SignIn(g), "Sign in to see yours".into(), None)),
                },
            }
        }
        o.append(&mut self.apple_tree());
        o
    }

    fn toggle_group(&mut self, g: usize) {
        self.held(0, |a| a.turn_group(g));
        self.cmds.push(Cmd::Save);
    }

    /// Open a playlist and play it from its first song, as soon as its songs are here.
    fn play_shelf(&mut self, i: usize) {
        self.open_list(i);
        self.go(1);
        self.play_open();
    }

    /// The open list from its first song. One that is still on its way plays when it is here.
    fn play_open(&mut self) {
        if self.load_error.is_some() {
            self.open_list(self.open);
        }
        if let Some(id) = self.loading.clone().or_else(|| self.smart_waits()) {
            self.start_all = Some(id);
            return self.say("It plays as soon as its songs are here.");
        }
        self.misses = 0;
        self.play_all(self.list.clone());
    }

    /// Play a list from the first song that works.
    fn play_all(&mut self, list: Arc<List>) {
        match list.tracks.iter().position(|t| !self.is_failed(t)).and_then(|i| self.queue.pick_in_list(&list, i)) {
            Some(p) => {
                self.launch(Some(p.clone()), p.track, 0.0, false);
                self.whole = Some(list);
            }
            None if list.tracks.is_empty() => self.say("This playlist has no songs yet."),
            None => self.warn("None of these songs can be played."),
        }
    }

    fn next_rows(&self) -> Vec<Row<'_>> {
        const FEW: usize = 5;
        if self.follows() {
            return self.room_rows();
        }
        let mut o = Vec::new();
        let back: Vec<_> = self.queue.returning().take(3).collect();
        if !back.is_empty() {
            o.push(Row::Head("RETURN TO".into(), String::new()));
            o.extend(back.into_iter().map(|t| Row::Song(t, From::Return)));
            o.push(Row::Blank);
        }
        o.push(Row::Head("ADDED BY YOU".into(), if self.queue.added.is_empty() { String::new() } else { "tools".into() }));
        if self.queue.added.is_empty() {
            o.push(Row::Note("  Press a on a song, or drag it here.".into()));
        }
        o.extend(self.queue.added.iter().map(|e| Row::Song(&e.track, From::Added(e.uid))));
        o.push(Row::Blank);
        let Some(c) = &self.queue.context else { return o };
        let loops = self.queue.loops();
        let room = self.width_of(0).saturating_sub(if loops { 13 } else { 4 });
        o.push(Row::Head(cut(&format!("THEN FROM {}", c.list.name.to_uppercase()), room), if loops { "repeats".into() } else { String::new() }));
        let left = c.order.len() - (c.pos + 1).min(c.order.len());
        if left == 0 {
            o.push(Row::Note(if loops { "  Starts again from the top." } else { if self.similar_follow() { "  Similar songs follow." } else { "  Nothing. This is the last song." } }.into()));
        }
        o.extend(self.queue.upcoming().take(if self.all { usize::MAX } else { FEW }).map(|(i, t)| Row::Song(t, From::Upcoming(i))));
        if left > FEW {
            o.push(Row::Do(Job::AllSongs, if self.all { "Show fewer".into() } else { format!("Show {} more", left - FEW) }, None));
        }
        o
    }

    fn eq_rows(&self) -> Vec<Row<'_>> {
        use EqRow::*;
        let mut o = vec![Row::Eq(On), Row::Eq(Preset), Row::Blank];
        o.extend((0..10).map(|b| Row::Eq(Band(b))));
        o.push(Row::Blank);
        o.extend([self.hear_line(), Row::Set(SetRow::Even), Row::Blank]);
        o.push(Row::Head("ADVANCED".into(), String::new()));
        o.extend([Preamp, Headroom, BandWidth, Width, Balance, Limiter].map(Row::Eq));
        o.push(Row::Blank);
        o.push(Row::Do(Job::ResetEq, "Set everything back to normal".into(), None));
        o
    }

    fn surround_rows(&self) -> Vec<Row<'_>> {
        let k = self.set.surround.kind;
        let mut o: Vec<Row> = (0..KINDS.len()).map(|i| Row::Sur(SurRow::Kind(i))).collect();
        o.extend([Row::Blank, Row::Head("WHERE THE SOUNDS ARE".into(), if self.placing { "arrows move it, enter when done".into() } else { "drag a sound, or press enter".into() }), Row::Sur(SurRow::Map), Row::Sur(SurRow::Spot), Row::Sur(SurRow::Motion), Row::Blank, Row::Head("SETTINGS".into(), String::new()), Row::Sur(SurRow::Amount)]);
        if matches!(k, Kind::EightD | Kind::SixteenD | Kind::Room) {
            o.push(Row::Sur(SurRow::Turn));
        }
        o.push(Row::Sur(SurRow::Distance));
        // On speakers only the halls have an echo: the room they stand in has its own.
        let hall = matches!(k, Kind::SmallRoom | Kind::Club | Kind::Cinema | Kind::ConcertHall | Kind::Cathedral | Kind::OpenAir | Kind::FrontRow);
        if hall || (!self.set.surround.speakers && !matches!(k, Kind::Natural | Kind::Wide)) {
            o.extend([SurRow::Echo, SurRow::Tone].map(Row::Sur));
        }
        o.push(Row::Sur(SurRow::Bass));
        o.push(Row::Sur(SurRow::Speakers));
        o
    }

    fn add_rows(&self) -> Vec<Row<'_>> {
        let mut o = vec![Row::Blank];
        if let Some(t) = self.adding.first() {
            let what = if self.adding.len() == 1 { cut(&t.title, 50) } else { count(self.adding.len(), "song") };
            o.extend([Row::Note(format!("Put {what} into:")), Row::Blank]);
        }
        let open = self.own_open().map(|p| p.id).filter(|_| self.adding.len() > 1);
        o.extend(self.own.all.iter().rev().filter(|p| Some(p.id) != open).map(|p| Row::Do(Job::Into(p.id), format!("{}   {}", p.name, count(p.tracks.len(), "song")), None)));
        o.push(Row::Do(Job::NewList, "New playlist".into(), None));
        if let [t] = &self.adding[..] {
            o.extend(self.follow_song_row(t).into_iter().flat_map(|r| [Row::Blank, r]));
        }
        if self.adding.len() == 1 {
            let mut theirs = self.account_lists();
            if !theirs.is_empty() {
                o.extend([Row::Blank, Row::Head("START FROM ONE IN YOUR ACCOUNTS".into(), String::new()), Row::Note("You get your own copy, with this song in it.".into())]);
                o.append(&mut theirs);
            }
        }
        o
    }

    fn account_lists(&self) -> Vec<Row<'_>> {
        self.shelves.iter().enumerate().filter(|(_, f)| f.service.is_some() && f.reusable()).map(|(i, f)| Row::Do(Job::Reuse(i), f.name.clone(), f.service)).collect()
    }

    /// Every playlist whose songs can be copied.
    fn reuse_rows(&self) -> Vec<Row<'_>> {
        let to = self.copy_to.and_then(|id| self.own.get(id));
        let mut o = vec![Row::Blank, Row::Note(match to {
            Some(p) => format!("Copy the songs into {} from:", cut(&p.name, 40)),
            None => "Choose one. You get a copy to change as you like; the first one stays as it is.".into(),
        }), Row::Blank, Row::Head("ON THIS PC".into(), String::new())];
        let n = o.len();
        for (i, f) in self.shelves.iter().enumerate().filter(|(_, f)| f.service.is_none() && f.reusable() && to.is_none_or(|p| f.id != ListId::Own(p.id))) {
            let songs = match f.id {
                ListId::Own(id) => self.own.get(id).map_or(0, |p| p.tracks.len()),
                _ => self.library.saved.len(),
            };
            if songs > 0 {
                o.push(Row::Do(Job::Reuse(i), format!("{}   {}", f.name, count(songs, "song")), None));
            }
        }
        if o.len() == n {
            o.push(Row::Note("  None with songs in it yet.".into()));
        }
        let mut theirs = self.account_lists();
        o.extend([Row::Blank, Row::Head("IN YOUR ACCOUNTS".into(), String::new())]);
        if theirs.is_empty() {
            o.push(Row::Note("  Press i to sign in to YouTube or Spotify, and your playlists there are here too.".into()));
        }
        o.append(&mut theirs);
        o
    }

    /// The song that plays and everything after it.
    fn in_queue(&self) -> Vec<Track> {
        let q = &self.queue;
        q.playing().into_iter().chain(q.added.iter().map(|e| &e.track)).chain(q.upcoming().map(|u| u.1)).filter(|t| t.service != Service::Podcast).take(crate::playlist::MAX_SONGS).cloned().collect()
    }

    /// Copy the songs of a playlist into one made here.
    fn reuse(&mut self, i: usize) {
        let Some((id, name)) = self.shelves.get(i).map(|f| (f.id.clone(), f.name.clone())) else { return };
        let (to, more) = (if self.mode == Mode::Reuse { self.copy_to } else { None }, std::mem::take(&mut self.adding));
        self.close_overlay();
        let c = Copying { id: id.clone(), name, to, more };
        if let Some(tracks) = self.kept_list(&id) {
            return self.copied(c, tracks);
        }
        self.say(format!("Getting the songs of {}...", cut(&c.name, 40)));
        self.copying.push(c);
        self.cmds.push(Cmd::Load(id));
    }

    fn copied(&mut self, c: Copying, mut tracks: Vec<Track>) {
        tracks.extend(c.more);
        match c.to {
            Some(id) => self.put_into(id, tracks),
            None => self.make(&c.name, &tracks, 0),
        }
    }

    /// A new playlist with these songs. It opens, unless somebody is typing.
    fn make(&mut self, name: &str, tracks: &[Track], missing: usize) {
        let id = self.own.create(name);
        self.own.add_all(id, tracks);
        let (name, n) = self.own.get(id).map(|p| (cut(&p.name, 40), p.tracks.len())).unwrap_or_default();
        self.own_changed();
        if self.typing == Typing::No {
            self.open_own(id);
        }
        self.say(if missing == 0 { format!("{} in {name}.", count(n, "song")) } else { format!("{} in {name}. {} could not be found.", count(n, "song"), count(missing, "song")) });
    }

    /// Playlists from elsewhere. Those that came before get only what is new.
    fn brought(&mut self, b: bring::Brought) {
        let (missing, skipped, files, note) = (b.missing, b.skipped, b.files, b.note.clone());
        let k = bring::keep(&mut self.own, b);
        let (made, all) = (k.made.len(), k.made.len() + k.added.len());
        let one = k.made.first().or(k.added.first().map(|a| &a.0)).copied();
        let mut m = match (one.and_then(|id| self.own.get(id)), all) {
            (Some(p), 1) => format!("{} in {}.", count(k.songs, if made == 1 { "song" } else { "new song" }), cut(&p.name, 40)),
            (Some(_), _) => format!("{} in {}.", count(k.songs, "new song"), count(all, "playlist")),
            _ if k.filled > 0 => format!("No new songs, but {} now known better.", if k.filled == 1 { "one is".into() } else { format!("{} are", k.filled) }),
            _ => "Nothing new: all of these songs are here already, or you took them out.".into(),
        };
        if missing > 0 {
            m += &format!(" {} could not be found.", count(missing, "song"));
        }
        if skipped > 0 {
            m += &format!(" {} left out.", count(skipped, "item"));
        }
        if files > 0 {
            m += &format!(" {} held no playlist.", count(files, "file"));
        }
        if !note.is_empty() {
            m = format!("{m} {note}");
        }
        if all > 0 {
            self.undo.push(Step::Brought(k.made, k.added));
            self.own_changed();
            if self.typing == Typing::No {
                if let (Some(id), 1) = (one, all) { self.open_own(id) } else { self.show_page(Page::Playlists) }
            }
        } else if k.filled > 0 {
            self.own_changed();
        }
        if note.is_empty() { self.say(m) } else { self.warn(m) }
    }

    /// The playlist made here that is open.
    fn own_open(&self) -> Option<&Playlist> {
        match self.shelves.get(self.open)?.id {
            ListId::Own(id) => self.own.get(id),
            _ => None,
        }
    }

    /// Any open list as a playlist, so that lists of the services can be exported and carried over too.
    fn as_playlist(&self) -> Playlist {
        self.own_open().cloned().unwrap_or_else(|| Playlist { id: 0, name: self.list.name.clone(), tracks: self.list.tracks.clone(), from: None })
    }

    fn manage_rows(&self) -> Vec<Row<'_>> {
        let n = |s: Service| self.list.tracks.iter().filter(|t| t.service == s).count();
        let mut o = vec![Row::Blank, Row::Note(format!("{}: {} from Spotify, {} from YouTube, {}{} on this PC", cut(&self.list.name, 40), n(Service::Spotify), n(Service::YouTube), Some(n(Service::Apple)).filter(|n| *n > 0).map_or(String::new(), |n| format!("{n} from Apple Music, ")), n(Service::Local)))];
        o.append(&mut self.smart_manage());
        if self.shelves[self.open].guest {
            o.extend([Row::Blank, Row::Do(Job::KeepList, "Keep it in my playlists".into(), None)]);
        }
        if !self.list.tracks.is_empty() {
            o.extend([Row::Blank, Row::Head("USE IT AGAIN".into(), String::new()), Row::Do(Job::CopyList, if self.smart_open().is_some() { "Freeze it with the songs it has now" } else { "Make my own copy, to change as I like" }.into(), None), Row::Do(Job::PutAll, "Put all its songs into another playlist".into(), None)]);
        }
        if let Some(w) = &self.work {
            o.extend([Row::Warn(w.clone()), Row::Do(Job::StopWork, "Stop this".into(), None)]);
        }
        o.extend([
            Row::Blank,
            Row::Head("DOWNLOAD".into(), String::new()),
            Row::Do(Job::SaveList, "Save every song to this PC".into(), None),
            self.offline_row(),
            Row::Blank,
            Row::Head("EXPORT TO A FILE".into(), String::new()),
            Row::Do(Job::Export(Format::Json), "TermiPlay file (.json), keeps everything".into(), None),
            Row::Do(Job::Export(Format::M3u8), "Playlist file (.m3u8), for other players".into(), None),
            Row::Do(Job::Export(Format::Csv), "Table (.csv), for spreadsheets and playlist services".into(), None),
            Row::Blank,
            Row::Head("CARRY OVER".into(), String::new()),
            Row::Do(Job::Carry(Service::YouTube), "Make a copy with every song from YouTube".into(), Some(Service::YouTube)),
            Row::Do(Job::Carry(Service::Spotify), "Make a copy with every song from Spotify".into(), Some(Service::Spotify)),
            Row::Do(Job::Upload(Service::YouTube), "Save it to my YouTube account".into(), Some(Service::YouTube)),
            Row::Do(Job::Upload(Service::Spotify), "Save it to my Spotify account".into(), Some(Service::Spotify)),
            Row::Blank,
            Row::Head("PLAYLISTS ON THIS PC".into(), String::new()),
            Row::Do(Job::NewList, "New playlist".into(), None),
            Row::Do(Job::ImportList, "Import a playlist".into(), None),
        ]);
        if let Some(p) = self.own_open() {
            o.append(&mut self.repair_rows(p.id));
            o.extend([Row::Do(Job::Rename, "Rename this playlist".into(), None), Row::Do(Job::DeleteList, "Delete this playlist".into(), None)]);
        }
        o
    }

    fn link_rows(&self, s: Service) -> Vec<Row<'_>> {
        let on = self.linked[slot(s)];
        let mut o = vec![Row::Blank, Row::Account(Some(s), s.name().into(), if on { "linked".into() } else { "not linked".into() }), Row::Blank];
        if on {
            o.extend([Row::Note("TermiPlay can save playlists to this account.".into()), Row::Blank, Row::Do(Job::Unlink(s), format!("Unlink {}", s.name()), None)]);
            return o;
        }
        o.push(Row::Note(format!("{} only lets you save playlists through your own free key. Once:", s.name())));
        o.extend(link::steps(s).iter().map(|l| Row::Note(l.to_string())));
        o.extend([Row::Blank, Row::Do(Job::LinkPage(s), "Open that page in the browser".into(), None), Row::Do(Job::LinkId(s), "Enter the Client ID".into(), None)]);
        o
    }

    fn account_rows(&self) -> Vec<Row<'_>> {
        let state = |s: Service| match &self.accounts[slot(s)] {
            Account::Out if s == Service::YouTube => "ready without an account".to_string(),
            Account::Out => "signed out".into(),
            Account::Busy => "signing in...".into(),
            Account::In(n) if n.is_empty() => "signed in".into(),
            Account::In(n) => format!("signed in as {n}"),
            Account::Failed(_) => "not signed in".into(),
        };
        let mut o = vec![Row::Blank, Row::Account(Some(Service::Spotify), "Spotify".into(), state(Service::Spotify))];
        if let Account::Failed(e) = &self.accounts[0] {
            o.push(Row::Warn(e.clone()));
        }
        if self.spotify_in() {
            o.push(Row::Do(Job::SpotifyOut, "Sign out of Spotify".into(), None));
        } else {
            o.push(Row::Do(Job::SpotifyIn, "Sign in to Spotify".into(), None));
        }
        o.extend([Row::Note(if matches!(self.accounts[0], Account::Busy) { "Finish in the browser page that opened. If it shows your account, just press Agree." } else { "Signing in needs Premium: Spotify plays its own sound in other programs only with that." }.into()), Row::Note("Without it, your Spotify songs play from YouTube. To bring a playlist here: open it in the Spotify app, press ctrl+A and ctrl+C there, then ctrl+V here.".into()), Row::Note("For all of them at once, drop a zip on this window: from exportify.app, or the \"Account data\" that Spotify sends you under Account, Privacy. That is also more exact: pasted links only tell the title, not the artist.".into()), Row::Blank, Row::Account(Some(Service::YouTube), "YouTube".into(), state(Service::YouTube))]);
        if let Account::Failed(e) = &self.accounts[1] {
            o.push(Row::Warn(e.clone()));
        }
        if matches!(self.accounts[1], Account::In(_)) || (self.set.youtube.is_some() && matches!(self.accounts[1], Account::Failed(_))) {
            o.push(Row::Do(Job::YouTubeOut, "Disconnect this YouTube account".into(), None));
        } else {
            o.push(Row::Do(Job::YouTubeIn, "Sign in to YouTube".into(), None));
            o.push(Row::Do(Job::YouTubeFile, "Use a cookies file".into(), None));
        }
        o.extend([
            Row::Note("A free account or Premium both work. It adds your own playlists and liked music.".into()),
            Row::Note(if matches!(self.accounts[1], Account::Busy) { "Sign in in the window that opened, then close that window. TermiPlay goes on by itself." } else { "Signing in opens a browser window. Sign in there, then close it. The login stays on this PC." }.into()),
            Row::Blank,
            Row::Head("SAVE PLAYLISTS TO YOUR ACCOUNTS".into(), String::new()),
            Row::Do(Job::Linking(Service::Spotify), format!("Spotify: {}", if self.linked[0] { "linked" } else { "link it with your own key" }), Some(Service::Spotify)),
            Row::Do(Job::Linking(Service::YouTube), format!("YouTube: {}", if self.linked[1] { "linked" } else { "link it with your own key" }), Some(Service::YouTube)),
            Row::Blank,
        ]);
        o.append(&mut self.apple_account());
        o.append(&mut self.scrobble_account());
        o.extend([Row::Blank, Row::Note(format!("Memory in use: {} MB", self.memory))]);
        o
    }

    fn help_rows(&self) -> Vec<Row<'_>> {
        const E: (&str, &str) = ("", "");
        let (a, b) = (HELP_A, HELP_B);
        if self.width_of(1) >= 96 {
            return (0..a.len().max(b.len())).map(|i| Row::Keys([a.get(i).copied().unwrap_or(E), b.get(i).copied().unwrap_or(E)])).collect();
        }
        a.iter().chain([&E]).chain(b).map(|k| Row::Keys([*k, E])).collect()
    }

    // ---- selection and scrolling ----

    /// First line of every row, and the number of lines in all.
    pub fn offsets(&self, rows: &[Row]) -> (Vec<usize>, usize) {
        let mut at = 0;
        let mut v = Vec::with_capacity(rows.len());
        for r in rows {
            v.push(at);
            at += self.height(r);
        }
        (v, at)
    }

    /// Lines that have to be seen of a selected row. Under a song in a roomy list is nothing but air.
    fn tall(&self, r: &Row) -> usize {
        if matches!(r, Row::Sur(SurRow::Map) | Row::Song(_, From::Tube(_) | From::Episode(_) | From::Going(_)) | Row::Tube(_)) { self.height(r) } else { 1 }
    }

    /// Move the selection to a row that can be selected, and the view to the selection.
    pub fn fix(&mut self, p: usize) {
        if p == 2 || (p == 1 && self.mode == Mode::Lyrics) {
            return; // follows the song
        }
        let (sel, off) = {
            let rows = self.rows(p);
            let (at, total) = self.offsets(&rows);
            let v = self.lines(p);
            let most = total.saturating_sub(v);
            let s = self.sel[p].min(rows.len().saturating_sub(1));
            let s = (s..rows.len()).chain((0..s).rev()).find(|&i| rows[i].can()).unwrap_or(0);
            let s = if p == 1 { self.past_switch(&rows, s) } else { s };
            let mut off = self.off[p].min(most);
            if rows.get(s).is_some_and(Row::can) {
                let first = rows.iter().take(s).all(|r| !r.can());
                if first && at[s] < v {
                    off = 0;
                } else if at[s] < off {
                    off = at[s];
                } else if at[s] + self.tall(&rows[s]) > off + v {
                    off = (at[s] + self.tall(&rows[s])).saturating_sub(v).min(at[s]);
                }
            }
            (s, off.min(most))
        };
        self.sel[p] = sel;
        self.off[p] = off;
    }

    fn leave(&mut self, p: usize) {
        let t = self.t;
        self.trails.retain(|r| t - r.2 < 280.0);
        self.trails.push((p, self.sel[p], t));
        if self.trails.len() > 6 {
            self.trails.remove(0);
        }
    }

    fn step(&mut self, p: usize, d: isize) {
        if p == 2 || (p == 1 && self.mode == Mode::Lyrics) {
            return self.scroll_lyrics(p, d);
        }
        let to = {
            let rows = self.rows(p);
            if !rows.iter().any(Row::can) {
                None
            } else {
                let can: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].can()).collect();
                let k = can.iter().position(|&i| i >= self.sel[p]).unwrap_or(can.len() - 1);
                Some(can[k.saturating_add_signed(d).min(can.len() - 1)])
            }
        };
        match to {
            Some(to) => {
                if to != self.sel[p] {
                    self.leave(p);
                }
                self.sel[p] = to;
                self.tube.switch |= p == 1 && to == 0;
                self.fix(p);
                if p == 1 {
                    self.try_out();
                }
            }
            None => self.scroll(p, d),
        }
    }

    /// Roll the view. The selection comes along, so it is always on a row you can see.
    fn scroll(&mut self, p: usize, d: isize) {
        if p == 2 || (p == 1 && self.mode == Mode::Lyrics) {
            return self.scroll_lyrics(p, d);
        }
        let (off, sel) = {
            let rows = self.rows(p);
            let (at, total) = self.offsets(&rows);
            let v = self.lines(p);
            let off = self.off[p].saturating_add_signed(d).min(total.saturating_sub(v));
            let seen: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].can() && at[i] >= off && at[i] + self.tall(&rows[i]) <= off + v).collect();
            let s = self.sel[p];
            (off, if seen.is_empty() || seen.contains(&s) { s } else if s < seen[0] { seen[0] } else { seen[seen.len() - 1] })
        };
        self.off[p] = off;
        self.sel[p] = sel;
    }

    /// Show the selected theme or visualizer at once.
    fn try_out(&mut self) {
        match self.rows(1).get(self.sel[1]) {
            Some(&Row::Theme(i)) => self.show_theme(i),
            Some(&Row::Vis(i)) => self.show_vis(i),
            _ => {}
        }
    }

    fn same_of(&self, r: &Row, i: usize) -> Same {
        match r {
            Row::Song(t, From::Added(u)) => Same::Song(t.service, t.id.clone(), *u),
            // The same song can be in two lists of a page.
            Row::Song(t, f) => Same::Song(t.service, t.id.clone(), match f { From::Recent(_) => 1, From::Most(_) => 2, From::Shelf(..) => 3, From::Tube(_) => 4, From::News(_) => 5, _ => 0 }),
            Row::Do(j, ..) => Same::Job(*j),
            Row::Shelf(n) => Same::Shelf(self.shelves[*n].id.key()),
            Row::Fold(g) => Same::Fold(*g),
            Row::Follow(f) => self.follow_same(*f, i),
            _ => Same::Other(i),
        }
    }

    fn same(&self, p: usize) -> Option<Same> {
        let rows = self.rows(p);
        rows.get(self.sel[p]).filter(|r| r.can()).map(|r| self.same_of(r, self.sel[p]))
    }

    /// Change something, and keep the selection on the same song although rows move.
    fn held<T>(&mut self, p: usize, f: impl FnOnce(&mut App) -> T) -> T {
        let id = self.same(p);
        let o = f(self);
        let at = id.and_then(|id| self.rows(p).iter().enumerate().position(|(i, r)| r.can() && self.same_of(r, i) == id));
        if let Some(i) = at {
            self.sel[p] = i;
        }
        self.fix(p);
        o
    }

    // ---- playing ----

    fn is_failed(&self, t: &Track) -> bool {
        self.failed.contains(&t.id)
    }

    pub fn has_failed(&self, t: &Track) -> bool {
        self.is_failed(t)
    }

    pub fn next_up(&self) -> Option<Pick> {
        if self.follows() {
            return self.room_next();
        }
        self.queue.next(&|t| self.is_failed(t))
    }

    fn launch(&mut self, pick: Option<Pick>, track: Track, at: f64, auto: bool) {
        if self.room_decides() {
            return;
        }
        // Somebody chose another song while one is heard: that one fades out.
        if !auto {
            if track.service != Service::Podcast {
                self.fade_over();
            }
            self.start_all = None;
        }
        self.whole = None;
        self.mix_anew();
        let at = self.room_left_at(pick.as_ref(), at);
        let at = self.pod_from(&track, at);
        self.pending = Some(Pending { track: track.clone(), pick, at, hold: auto && self.focus_holds(), since: self.t, auto });
        self.cmds.push(Cmd::Start(track, at));
    }

    /// The song that is heard fades out when the next one starts.
    fn fade_over(&mut self) {
        if self.pod_on() {
            return;
        }
        if let (true, false, false, Some(now)) = (self.loaded, self.paused, self.over, self.now()) {
            let left = if now.secs > 0 { (now.secs as f64 - self.at).max(0.0) / self.pace() } else { f64::MAX };
            self.cmds.push(Cmd::Fade((self.set.switch as f64).min(left) as f32));
        }
    }

    pub(super) fn play(&mut self, pick: Pick) {
        // A file may only have been on a drive that wasn't plugged in.
        if matches!(pick.track.service, Service::Local | Service::Podcast) {
            self.failed.remove(&pick.track.id);
        }
        if self.is_failed(&pick.track) {
            let t = cut(&pick.track.title, 30);
            return self.warn(format!("{t} can't be played. Choose another version."));
        }
        self.misses = 0;
        self.launch(Some(pick.clone()), pick.track, 0.0, false);
    }

    fn advance_song(&mut self, auto: bool) {
        // The room says when its next song comes.
        if self.follows() && (auto || self.room_decides()) {
            return;
        }
        match self.next_up() {
            Some(p) => self.launch(Some(p.clone()), p.track, 0.0, auto),
            None => {
                if self.now().is_none() {
                    return self.say("Nothing is queued. Press / to find a song.");
                }
                self.paused = true;
                self.ended = true;
                self.cmds.push(Cmd::Pause(true));
                if auto && self.more_is_coming() {
                    self.more = true;
                    return self.say("Looking for similar songs...");
                }
                self.say("The queue has finished. Press space to play it again.");
            }
        }
    }

    fn previous(&mut self) {
        if self.room_decides() {
            return;
        }
        if self.pending.is_some() {
            return self.cancel();
        }
        if self.at <= 3.0 {
            if let Some(p) = self.queue.back() {
                return self.launch(Some(p.clone()), p.track, 0.0, false);
            }
            self.say("This is the first song you played.");
        }
        self.seek(0.0);
    }

    fn cancel(&mut self) {
        if let Some(p) = self.pending.take() {
            self.cmds.push(Cmd::Cancel);
            if self.move_on(p.hold || p.auto) {
                return;
            }
            match self.now().filter(|_| self.loaded && !self.paused).map(|t| cut(&t.title, 40)) {
                Some(t) => self.say(format!("Cancelled. {t} keeps playing.")),
                None => self.say("Cancelled."),
            }
        }
    }

    /// The song before the one that isn't coming has ended already, so the queue goes on. True when it does.
    fn move_on(&mut self, hold: bool) -> bool {
        if !self.over {
            return false;
        }
        // Space plays again from here.
        let stop = self.sleep.take_if(|s| *s == Sleep::AfterSong).is_some();
        if hold || stop || self.paused {
            (self.ended, self.paused, self.over) = (true, true, false);
            if stop {
                self.sleep_won();
            }
            return false;
        }
        if self.queue.repeat == Repeat::Song {
            if let Some(t) = self.now().cloned() {
                self.launch(None, t, 0.0, true);
                return true;
            }
        }
        self.advance_song(true);
        true
    }

    fn toggle(&mut self) {
        if self.room_pause(None) {
            return;
        }
        self.more = false;
        if let Some(p) = &mut self.pending {
            p.hold = !p.hold;
            let (hold, t) = (p.hold, cut(&p.track.title, 30));
            // A song that starts paused leaves nothing behind that would be heard later.
            if hold { self.cmds.push(Cmd::Fade(0.0)) } else { self.fade_over() }
            return self.say(if hold { format!("{t} will start paused.") } else { format!("{t} will play when it is ready.") });
        }
        let Some(now) = self.now().cloned() else { return self.say("Choose a song first. Press / to search.") };
        if self.ended {
            if let Some(p) = self.queue.restart() {
                return self.launch(Some(p.clone()), p.track, 0.0, false);
            }
            return self.launch(None, now, 0.0, false);
        }
        if !self.loaded {
            return self.launch(None, now, self.at, false);
        }
        self.paused = !self.paused;
        self.cmds.push(Cmd::Pause(self.paused));
    }

    fn seek(&mut self, to: f64) {
        if self.room_decides() {
            return;
        }
        let Some(t) = self.now() else { return };
        let end = t.secs as f64;
        let to = if end > 0.0 { to.clamp(0.0, (end - 1.0).max(0.0)) } else { to.max(0.0) };
        self.at = to;
        self.over = false;
        self.mix_anew();
        if self.loaded {
            self.cmds.push(Cmd::Seek(to));
        }
        if self.ended {
            self.ended = false;
            self.more = false;
            self.cmds.push(Cmd::Pause(self.paused));
        }
    }

    fn volume(&mut self, v: i32) {
        let (was, v) = (self.set.volume, v.clamp(0, MAX_VOLUME as i32) as u16);
        if !self.muted && was == v {
            return self.say(if v == 0 { "Volume is at 0." } else { "Volume is at its highest, 200%." });
        }
        self.muted = false;
        self.set.volume = v;
        self.send_volume();
        if was <= 100 && v > 100 {
            self.say("Louder than 100%. Loud songs may distort.");
        }
    }

    fn add(&mut self, t: &Track, first: bool) {
        let uid = self.held(0, |a| a.queue.add(t, first));
        self.queue_step();
        self.flash = Some((uid, self.t));
        self.say(format!("{}: {}. Press u to undo.", if first { "Playing next" } else { "Added to the queue" }, cut(&t.title, 50)));
    }

    fn remove(&mut self, uid: u64) {
        if let Some(t) = self.held(0, |a| a.queue.remove(uid)) {
            self.queue_step();
            self.say(format!("Removed {}. Press u to undo.", cut(&t.title, 50)));
        }
    }

    /// The queue was changed in a way that it can undo.
    fn queue_step(&mut self) {
        self.undo.push(Step::Queue(self.queue.step()));
    }

    /// The steps of the queue, to be put away with it. What was done to playlists and the equalizer stays.
    fn queue_steps(&mut self) -> Vec<Step> {
        let (away, stay) = std::mem::take(&mut self.undo).into_iter().partition(|s| matches!(s, Step::Queue(_)));
        self.undo = stay;
        away
    }

    /// A queue is back with its steps. They go below what was done since, and those of the queue it takes over from are gone.
    fn steps_back(&mut self, mut kept: Vec<Step>) {
        self.queue_steps();
        kept.append(&mut self.undo);
        self.undo = kept;
    }

    fn undo(&mut self) {
        while matches!(self.undo.last(), Some(Step::Queue(n)) if !self.queue.can_undo(*n)) {
            self.undo.pop();
        }
        match self.undo.pop() {
            None => self.say("There is nothing to undo."),
            Some(Step::Equalizer(e)) => {
                self.set.equalizer = e;
                self.cmds.push(Cmd::Equalizer);
                self.say("The equalizer is back as it was.");
            }
            Some(Step::List(at, p)) => {
                self.own.restore(at, p);
                self.own_changed();
                self.say("The playlist is back.");
            }
            Some(Step::Put(id, songs)) => {
                self.own.take_out(id, &songs);
                self.own_changed();
                self.say(format!("Took {} out again.", count(songs.len(), "song")));
            }
            Some(Step::Swap(h, done)) => self.swap_back(h, done),
            Some(Step::Followed(id)) => self.follow_undone(id),
            Some(Step::Unfollowed(a)) => self.follow_back(a),
            Some(Step::Smart(at, s)) => self.smart_back(at, s),
            Some(Step::Rule(id, at, r)) => self.rule_back(id, at, r),
            Some(Step::Brought(made, added)) => {
                made.iter().for_each(|id| drop(self.own.remove(*id)));
                made.iter().for_each(|id| self.offline_removed(*id));
                added.iter().for_each(|(id, songs)| self.own.take_out(*id, songs));
                self.own_changed();
                self.say("What you brought in is out again.");
            }
            Some(Step::Song(id, at, t)) => {
                if self.own.put_back(id, at, t) {
                    self.own_changed();
                    self.say("The song is back in the playlist.");
                } else {
                    self.say("The playlist this song was in is gone.");
                }
            }
            Some(Step::Queue(_)) => match self.held(0, |a| a.queue.undo()) {
                Undone::Nothing => self.say("There is nothing to undo."),
                Undone::Done(m) => self.say(m),
                Undone::Replay(t) => {
                    self.say(format!("Back to {}.", cut(&t.title, 40)));
                    self.launch(None, t, 0.0, false);
                }
            },
        }
    }

    fn swap(&mut self, d: isize) {
        let uid = match self.rows(0).get(self.sel[0]) {
            Some(Row::Song(_, From::Added(u))) => *u,
            _ => return self.say("Select a song you added, then move it."),
        };
        if self.held(0, |a| a.queue.swap(uid, d)) {
            self.leave(0);
        }
    }

    fn keep(&mut self, t: &Track) {
        if self.pod_out(&mut vec![t.clone()]) {
            return;
        }
        let saved = &mut self.library.saved;
        let m = if let Some(i) = saved.iter().position(|s| s == t) {
            saved.remove(i);
            format!("{} is no longer in Saved songs.", cut(&t.title, 40))
        } else {
            saved.insert(0, t.clone());
            format!("Kept {} in Saved songs.", cut(&t.title, 40))
        };
        if self.shelves[self.open].id == ListId::Saved {
            let list = self.shared(List { from: ListId::Saved.key(), name: "Saved songs".into(), tracks: self.library.saved.clone() });
            self.held(1, |a| a.list = list);
        }
        self.cmds.push(Cmd::Save);
        self.say(m);
    }

    // ---- equalizer ----

    fn eq(&mut self, f: impl FnOnce(&mut Equalizer)) {
        f(&mut self.set.equalizer);
        self.cmds.push(Cmd::Equalizer);
    }

    fn eq_band(&mut self, b: usize, db: f32) {
        self.eq(|e| {
            e.gain[b] = db.clamp(-12.0, 12.0);
            e.mine = Some(e.gain);
            e.preset = "My settings".into();
            e.on = true;
        });
    }

    fn eq_preset(&mut self, d: i32) {
        self.eq(|e| {
            let n = PRESETS.len() as i32 + e.mine.is_some() as i32;
            let now = PRESETS.iter().position(|p| p.0 == e.preset).map_or(n - 1, |i| i as i32);
            let to = (now + d).rem_euclid(n) as usize;
            (e.preset, e.gain) = PRESETS.get(to).map_or_else(|| ("My settings".into(), e.mine.unwrap_or_default()), |p| (p.0.into(), p.1));
            e.on = true;
        });
    }

    /// Change an equalizer line by one step, or by a click that gives the place from 0 to 1.
    fn eq_change(&mut self, r: EqRow, d: i32, to: Option<f32>) {
        let e = self.set.equalizer.clone();
        let pick = |lo: f32, hi: f32, now: f32, step: f32| to.map_or(now + d as f32 * step, |k| ((lo + (hi - lo) * k) / step).round() * step).clamp(lo, hi);
        match r {
            EqRow::On => {
                self.eq(|e| e.on = !e.on);
                let e = &self.set.equalizer;
                let m = if e.on { format!("Equalizer on: {}.", e.preset) } else { "Equalizer off.".into() };
                self.say(m);
            }
            EqRow::Preset => self.eq_preset(d.signum()),
            EqRow::Band(b) => self.eq_band(b, pick(-12.0, 12.0, e.gain[b], 1.0)),
            EqRow::Preamp => self.eq(|x| (x.preamp, x.on) = (pick(-12.0, 12.0, e.preamp, 1.0), true)),
            EqRow::Headroom => self.eq(|x| x.headroom = !x.headroom),
            EqRow::BandWidth => {
                const ALL: [BandWidth; 3] = [BandWidth::Narrow, BandWidth::Normal, BandWidth::Wide];
                let i = ALL.iter().position(|b| *b == e.bandwidth).unwrap_or(1) as i32;
                self.eq(|x| x.bandwidth = ALL[(i + d.signum()).rem_euclid(3) as usize]);
            }
            EqRow::Width => self.eq(|x| (x.width, x.on) = (pick(0.0, 200.0, e.width as f32, 10.0) as u16, true)),
            EqRow::Balance => self.eq(|x| (x.balance, x.on) = (pick(-100.0, 100.0, e.balance as f32, 10.0) as i16, true)),
            EqRow::Limiter => self.eq(|x| x.limiter = !x.limiter),
        }
    }

    fn eq_reset(&mut self) {
        let was = self.set.equalizer.clone();
        self.eq(|e| *e = Equalizer { on: was.on, mine: was.mine, ..Equalizer::default() });
        self.undo.push(Step::Equalizer(was));
        self.say("The equalizer is back to normal. Press u to undo.");
    }

    // ---- views ----

    fn go(&mut self, p: usize) {
        if self.focus != p {
            self.line_at = self.t;
        }
        // A side that is folded away opens when it is wanted.
        if self.shut(p) {
            self.held(1, |a| a.set.folded[p / 2] = false);
            self.cmds.push(Cmd::Save);
        }
        self.focus = p;
        self.typing = Typing::No;
    }
    fn turn(&mut self) {
        self.view = self.t;
        self.trails.clear();
    }
    fn top(&mut self) {
        self.sel[1] = 0;
        self.off[1] = 0;
        self.fix(1);
    }
    fn show_theme(&mut self, i: usize) {
        if i != self.theme {
            self.fade = (self.set.effects != "off").then_some((self.theme, self.t));
            self.theme = i;
            self.tint_wanted();
        }
    }
    fn show_vis(&mut self, i: usize) {
        if i != self.vis {
            self.vis = i;
            self.vis_at = self.t;
        }
    }
    /// On to another visualizer, unless one is being chosen. Seven further each time, so all 24 have their turn and neighbours don't follow each other.
    fn turn_vis(&mut self) {
        if self.mode != Mode::Visualizers && self.set.effects != "off" {
            self.show_vis((self.vis + 7) % vis::NAMES.len());
            self.set.visualizer = vis::NAMES[self.vis].0.into();
        }
    }
    fn untry(&mut self) {
        self.show_theme(theme::find(&self.set.theme));
        self.show_vis(vis::NAMES.iter().position(|v| v.0 == self.set.visualizer).unwrap_or(0));
    }

    fn overlay(&mut self, m: Mode) {
        if self.mode == m {
            return self.close_overlay();
        }
        self.untry();
        self.stack.push(Under { mode: self.mode, focus: self.focus, sel: self.sel[1], off: self.off[1] });
        self.mode = m;
        self.wide = false;
        self.go(1);
        self.top();
        match m {
            Mode::Themes => {
                let at = self.rows(1).iter().position(|r| matches!(r, Row::Theme(i) if *i == self.theme));
                self.sel[1] = at.unwrap_or(0);
            }
            Mode::Visualizers => self.sel[1] = self.vis,
            _ => {}
        }
        self.fix(1);
        self.turn();
    }

    fn close_overlay(&mut self) {
        self.follow_seen();
        if self.mode == Mode::AddTo {
            self.adding.clear();
        }
        if self.mode == Mode::Lyrics {
            self.karaoke_opened = false;
        }
        self.untry();
        self.turn();
        self.typing = Typing::No;
        if let Some(u) = self.stack.pop() {
            (self.mode, self.focus, self.sel[1], self.off[1]) = (u.mode, u.focus, u.sel, u.off);
            self.fix(1);
            self.follow_open();
        }
    }

    fn close_all(&mut self) {
        while !self.stack.is_empty() {
            self.close_overlay();
        }
        self.wide = false;
    }

    fn open_search(&mut self) {
        self.close_all();
        if self.mode != Mode::Search {
            self.place = Some((self.focus, self.sel[1], self.off[1], self.mode));
            self.mode = Mode::Search;
            self.top();
            self.turn();
        }
        self.go(1);
        self.typing = Typing::Search;
        self.fresh = !self.text.is_empty();
        self.cmds.push(Cmd::Warm);
    }

    fn back(&mut self) {
        if matches!(self.typing, Typing::Line(_)) {
            self.typing = Typing::No;
        } else if self.wide {
            self.wide = false;
            self.turn();
        } else if !self.stack.is_empty() {
            self.close_overlay();
        } else if self.mode == Mode::Search {
            self.typing = Typing::No;
            self.turn();
            match self.place.take() {
                Some((f, s, o, m)) => (self.focus, self.sel[1], self.off[1], self.mode) = (f, s, o, m),
                None => self.mode = Mode::Page(self.page),
            }
            self.fix(1);
            self.follow_open();
        } else if self.pending.is_some() {
            self.cancel();
        } else if self.mode == Mode::List {
            self.show_page(self.page);
        } else if self.mode == Mode::Page(Page::Explore) && self.mood.is_some() {
            self.page_job(Job::AllExplore);
        } else if self.pod_back() {
        } else if self.tube_back() {
        } else if self.mode != Mode::Page(Page::Home) {
            self.show_page(Page::Home);
        }
    }

    /// Show a page, with the cursor where it was.
    pub fn show_page(&mut self, p: Page) {
        self.tube.switch = false;
        self.close_all();
        self.mind();
        self.turn();
        self.typing = Typing::No;
        self.place = None;
        self.page = p;
        self.mode = Mode::Page(p);
        (self.sel[1], self.off[1]) = self.spots[p as usize];
        self.go(1);
        self.fix(1);
        self.follow_open();
        if matches!(p, Page::Home | Page::Explore) && self.explore.is_none() && !std::mem::replace(&mut self.exploring, true) {
            self.cmds.push(Cmd::Explore(None));
        }
        if p == Page::Podcasts {
            self.pod_shown();
        }
        if p == Page::YouTube && self.set.tube.all {
            self.tube_show();
        } else if let Some(s) = p.service().filter(|s| self.homes[slot(*s)].is_none()) {
            self.ask_front(s);
        }
    }

    /// Ask a service for its home page, unless that is going on.
    pub(super) fn ask_front(&mut self, s: Service) {
        // Spotify only shows its pages to an account.
        if (s == Service::YouTube || self.spotify_in()) && !std::mem::replace(&mut self.homing[slot(s)], true) {
            // A few songs to start from.
            let from = self.recent.iter().filter(|t| t.service == s).take(3).cloned().collect();
            self.cmds.push(Cmd::Front(s, from));
        }
    }

    /// Remember the cursor of the page that is about to go.
    fn mind(&mut self) {
        self.follow_seen();
        if let Mode::Page(p) = self.mode {
            self.spots[p as usize] = (self.sel[1], self.off[1]);
        }
    }

    pub fn open_list(&mut self, i: usize) {
        self.close_all();
        self.mind();
        self.turn();
        self.typing = Typing::No;
        self.mode = Mode::List;
        self.place = None;
        self.open = i;
        self.load_error = None;
        self.start_all = None;
        let (id, name) = (self.shelves[i].id.clone(), self.shelves[i].name.clone());
        let kept = self.kept_now(&id);
        if kept.is_some() && self.offline_from_web(&id.key()) {
            // What is known is shown at once, and what is new follows.
            self.cmds.push(Cmd::Load(id.clone()));
        }
        let playing = self.queue.context.as_ref().map(|c| c.list.clone()).filter(|l| l.from == id.key() && !l.tracks.is_empty() && id != ListId::Saved);
        self.loading = None;
        if let Some(tracks) = kept {
            self.list = self.shared(List { from: id.key(), name, tracks });
        } else if let Some(l) = playing {
            self.list = l;
        } else {
            self.list = Arc::new(List { from: id.key(), name, tracks: Vec::new() });
            self.loading = Some(id.clone());
            if !matches!(id, ListId::Smart(_)) {
                self.cmds.push(Cmd::Load(id));
            }
        }
        self.top();
    }

    /// The list itself when it is here already: each song that was played keeps its whole list.
    fn shared(&self, l: List) -> Arc<List> {
        std::iter::once(&self.list).chain(self.queue.lists()).find(|x| x.same(&l)).cloned().unwrap_or_else(|| Arc::new(l))
    }

    /// The songs of a list that is on this PC.
    fn kept_list(&self, id: &ListId) -> Option<Vec<Track>> {
        Some(match id {
            ListId::Saved => self.library.saved.clone(),
            ListId::Own(o) => self.own.get(*o).map(|p| p.tracks.clone()).unwrap_or_default(),
            ListId::Downloads => self.downloads.iter().map(|d| d.0.clone()).collect(),
            ListId::Local => self.music.iter().map(track_of).collect(),
            ListId::Smart(id) => self.smart_songs(*id),
            _ => return self.offline_stored(&id.key()),
        })
    }

    /// A list on this PC changed while it may be open.
    fn refresh(&mut self, id: ListId) {
        self.offline_changed();
        if self.shelves[self.open].id == id {
            if let Some(tracks) = self.kept_now(&id) {
                let list = self.shared(List { from: id.key(), name: self.list.name.clone(), tracks });
                return self.held(1, |a| a.list = list);
            }
        }
        self.held(1, |_| ());
    }

    /// Rebuild the library: saved songs, then each service's playlists.
    fn shelve(&mut self, s: Service, lists: Vec<(ListId, String)>) {
        self.held(0, |a| a.held(1, |a| a.shelve_now(s, lists)));
    }

    fn shelve_now(&mut self, s: Service, lists: Vec<(ListId, String)>) {
        let open = self.shelves.get(self.open).map(|f| f.id.clone()).unwrap_or(ListId::Saved);
        // A list from a link that is still loading isn't in the library yet.
        let linked = self.shelves.get(self.open).filter(|f| f.guest || (f.name == "New playlist" && f.service.is_some())).map(|f| Shelf { id: f.id.clone(), name: f.name.clone(), service: f.service, guest: f.guest });
        let mut all = vec![Shelf { id: ListId::Saved, name: "Saved songs".into(), service: None, guest: false }];
        all.extend(self.own.all.iter().map(|p| Shelf { id: ListId::Own(p.id), name: p.name.clone(), service: None, guest: false }));
        all.extend(self.smart_shelves());
        all.extend([(ListId::Downloads, "Downloads"), (ListId::Local, "My music")].map(|(id, n)| Shelf { id, name: n.into(), service: None, guest: false }));
        for one in [Service::Spotify, Service::YouTube, Service::Apple] {
            if one == s {
                all.extend(lists.iter().map(|(id, name)| Shelf { id: id.clone(), name: name.clone(), service: Some(one), guest: false }));
            } else {
                all.extend(self.shelves.drain(..).filter(|f| f.service == Some(one) && !f.guest).collect::<Vec<_>>());
            }
            // Playlists added by link stay, whoever is signed in.
            for (id, name) in self.library.playlists.iter().chain(&self.offline_shelves()) {
                let id = apple::kept_id(id);
                if apple::service_of(&id) == one && !all.iter().any(|f| f.id == id) {
                    all.push(Shelf { id, name: name.clone(), service: Some(one), guest: false });
                }
            }
        }
        self.shelves = all;
        if let Some(f) = linked.filter(|l| !self.shelves.iter().any(|f| f.id == l.id)) {
            self.shelves.push(f);
        }
        self.open = self.shelves.iter().position(|f| f.id == open).unwrap_or(0);
        self.fix(1);
    }

    fn open_link(&mut self, id: ListId) {
        let i = self.shelves.iter().position(|f| f.id == id).unwrap_or_else(|| {
            let service = apple::service_of(&id);
            self.shelves.push(Shelf { id, name: "New playlist".into(), service: Some(service), guest: false });
            self.shelves.len() - 1
        });
        self.text.clear();
        self.open_list(i);
        self.fix(0);
    }

    fn find_playing(&mut self) {
        let Some(now) = self.now().cloned() else { return self.say("Nothing is playing.") };
        if !self.list.tracks.contains(&now) {
            if let Some(l) = self.queue.context.as_ref().map(|c| c.list.clone()).filter(|l| l.tracks.contains(&now)) {
                match self.shelves.iter().position(|f| f.id.key() == l.from) {
                    Some(i) => {
                        self.open_list(i);
                        // Lists on this PC show what is in them now; the others what is playing.
                        if !matches!(self.shelves[i].id, ListId::Smart(_)) && self.kept_list(&self.shelves[i].id).is_none() {
                            self.loading = None;
                            self.cmds.retain(|c| !matches!(c, Cmd::Load(_)));
                            self.list = l;
                        } else if !self.list.tracks.contains(&now) {
                            return self.say(format!("{} is no longer in this list.", cut(&now.title, 40)));
                        }
                    }
                    None if l.from.starts_with("own:") || l.from.starts_with("smart:") => return self.say(format!("The playlist {} comes from was deleted.", cut(&now.title, 40))),
                    None => return self.say(format!("The list {} comes from isn't in your library now.", cut(&now.title, 40))),
                }
            } else {
                return self.say(format!("{} isn't in an open list. You picked it yourself.", cut(&now.title, 40)));
            }
        }
        self.close_all();
        self.mind();
        (self.place, self.mode) = (None, Mode::List);
        self.turn();
        self.go(1);
        self.sel[1] = self.list.tracks.iter().position(|t| *t == now).unwrap_or(0);
        self.fix(1);
    }

    // ---- what Enter does ----

    fn activate(&mut self, p: usize) {
        enum Do {
            Song(Track, From),
            Shelf(usize),
            Fold(usize),
            Job(Job),
            Theme(usize),
            Vis(usize),
            Eq(EqRow),
            Sur(SurRow),
            Find,
            Open(usize, usize),
            Set(SetRow),
            Tube(tube::TubeRow),
            Follow(follow::FollowRow),
            /// A song that isn't being saved now, with its list when it should be tried again.
            Saved(Option<(Track, Option<String>)>),
        }
        let what = match self.rows(p).get(self.sel[p]) {
            Some(Row::Song(t, f)) => Do::Song((*t).clone(), *f),
            Some(Row::Shelf(i)) => Do::Shelf(*i),
            Some(Row::Fold(g)) => Do::Fold(*g),
            Some(Row::Do(j, ..)) => Do::Job(*j),
            Some(Row::Theme(i)) => Do::Theme(*i),
            Some(Row::Vis(i)) => Do::Vis(*i),
            Some(Row::Eq(r)) => Do::Eq(*r),
            Some(Row::Sur(r)) => Do::Sur(*r),
            Some(Row::Find) => Do::Find,
            Some(Row::Open(s, i)) => Do::Open(*s, *i),
            Some(Row::Set(r)) => Do::Set(*r),
            Some(Row::Tube(r)) => Do::Tube(*r),
            Some(Row::Follow(r)) => Do::Follow(*r),
            Some(Row::Save(i)) => Do::Saved(self.items.get(*i).filter(|i| !busy(&i.state)).map(|i| (i.track.clone(), matches!(i.state, save::State::Failed(_) | save::State::Stopped).then(|| i.list.clone())))),
            _ => return,
        };
        match what {
            Do::Song(t, f) => {
                let pick = match f {
                    From::List(i) => self.queue.pick_in_list(&self.list, i),
                    From::Found | From::Episode(_) | From::Going(_) => Some(self.queue.pick_single(&t)),
                    From::Added(u) => self.queue.pick_added(u),
                    From::Upcoming(i) => self.queue.pick_upcoming(i),
                    From::Return => self.queue.next(&|_| false),
                    From::Tube(i) => self.tube_pick(&t, i),
                    From::News(n) => self.follow_pick(n),
                    From::Recent(_) | From::Most(_) | From::Shelf(..) | From::Described(_) => self.page_list(f).and_then(|(l, i)| self.queue.pick_in_list(&l, i)),
                };
                if let Some(pick) = pick {
                    self.play(pick);
                }
            }
            Do::Shelf(i) => {
                self.open_list(i);
                self.go(1);
            }
            Do::Fold(g) => self.toggle_group(g),
            Do::Theme(i) => {
                self.set.theme = THEMES[i].name.into();
                self.close_overlay();
                self.cmds.push(Cmd::Save);
                self.say(format!("Theme set to {}.", THEMES[i].name));
            }
            Do::Vis(i) => {
                self.set.visualizer = vis::NAMES[i].0.into();
                self.close_overlay();
                self.cmds.push(Cmd::Save);
                let more = if self.stage_seen() { "" } else { " Press z to see it." };
                self.say(format!("Visualizer set to {}.{more}", vis::NAMES[i].0));
            }
            Do::Eq(EqRow::Band(b)) => self.eq_band(b, 0.0),
            Do::Eq(EqRow::Preamp) => self.eq(|e| e.preamp = 0.0),
            Do::Eq(EqRow::Width) => self.eq(|e| e.width = 100),
            Do::Eq(EqRow::Balance) => self.eq(|e| e.balance = 0),
            Do::Eq(r) => self.eq_change(r, 1, None),
            Do::Job(j) => self.job(j),
            Do::Sur(SurRow::Map) => {
                self.placing = !self.placing;
                let m = if self.placing { format!("The arrow keys move {} now. Press enter when it is right.", SPOTS[self.spot].to_lowercase()) } else { "It stays there.".into() };
                self.say(m);
            }
            Do::Sur(r) => self.surround_change(r, 1, None),
            Do::Find => self.open_search(),
            Do::Open(s, i) => self.open_guest(s, i),
            Do::Set(r @ (SetRow::Speed | SetRow::Pitch | SetRow::Loop)) => self.practice_reset(r),
            Do::Set(r) => self.set_change(r, 1),
            Do::Tube(r) => self.tube_enter(r),
            Do::Follow(r) => self.follow_enter(r),
            Do::Saved(Some((t, Some(list)))) => self.save_songs(vec![t], &list),
            Do::Saved(Some((t, None))) => {
                let pick = self.queue.pick_single(&t);
                self.play(pick);
            }
            Do::Saved(None) => self.say("This song is still being saved. Press x to stop."),
        }
    }

    fn ask(&mut self, a: Ask) {
        self.typing = Typing::Line(a);
        self.path.clear();
        self.say(a.hint());
    }

    fn surround(&mut self, f: impl FnOnce(&mut Surround)) {
        f(&mut self.set.surround);
        self.cmds.push(Cmd::Surround);
    }

    fn surround_change(&mut self, r: SurRow, d: i32, to: Option<f32>) {
        let s = self.set.surround.clone();
        let pick = |lo: f32, hi: f32, now: f32, step: f32| to.map_or(now + d as f32 * step, |k| ((lo + (hi - lo) * k) / step).round() * step).clamp(lo, hi);
        match r {
            SurRow::Kind(i) => {
                self.surround(|s| s.kind = KINDS[i].0);
                self.say(if i == 0 { "Surround is off.".into() } else { format!("Surround: {}. It works best with headphones.", KINDS[i].1) });
                self.cmds.push(Cmd::Save);
            }
            SurRow::Map => {}
            SurRow::Spot => self.spot = (self.spot as i32 + d.signum()).rem_euclid(SPOTS.len() as i32) as usize,
            SurRow::Motion => {
                const ALL: [Motion; 3] = [Motion::Still, Motion::Circle, Motion::Swing];
                let n = ALL.iter().position(|m| *m == s.spots[self.spot].motion).unwrap_or(0) as i32;
                let (i, to) = (self.spot, ALL[(n + d.signum()).rem_euclid(3) as usize]);
                self.surround(|s| (s.spots[i].motion, s.kind) = (to, Kind::Room));
            }
            SurRow::Amount => self.surround(|x| x.amount = pick(0.0, 100.0, s.amount as f32, 5.0) as u8),
            SurRow::Turn => self.surround(|x| x.turn = pick(3.0, 30.0, s.turn, 1.0)),
            SurRow::Distance => self.surround(|x| x.distance = pick(0.0, 100.0, s.distance as f32, 5.0) as u8),
            SurRow::Tone => self.surround(|x| x.tone = pick(0.0, 100.0, s.tone as f32, 5.0) as u8),
            SurRow::Bass => self.surround(|x| x.bass = pick(0.0, 100.0, s.bass as f32, 5.0) as u8),
            SurRow::Echo => self.surround(|x| x.echo = pick(0.0, 100.0, s.echo as f32, 5.0) as u8),
            SurRow::Speakers => self.surround(|x| x.speakers = !x.speakers),
        }
        self.fix(1);
    }

    /// Put the chosen sound here: right and forward of the listener, each -1 to 1.
    fn place_spot(&mut self, x: f32, y: f32) {
        let i = self.spot;
        self.surround(|s| {
            (s.spots[i].x, s.spots[i].y) = (x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0));
            s.kind = Kind::Room;
        });
    }

    /// Take the playlists made here into the library again after a change.
    pub fn show_own(&mut self) {
        self.held(0, |a| a.show_own_now());
    }

    fn show_own_now(&mut self) {
        self.offline_changed();
        let open = self.shelves.get(self.open).map(|f| f.id.clone());
        self.shelves.retain(|f| !matches!(f.id, ListId::Own(_) | ListId::Smart(_)));
        let own: Vec<Shelf> = self.own.all.iter().map(|p| Shelf { id: ListId::Own(p.id), name: p.name.clone(), service: None, guest: false }).chain(self.smart_shelves()).collect();
        self.shelves.splice(1..1, own);
        match self.shelves.iter().position(|f| Some(&f.id) == open.as_ref()) {
            Some(i) => {
                self.open = i;
                if let Some(p) = self.own_open() {
                    let list = self.shared(List { from: ListId::Own(p.id).key(), name: p.name.clone(), tracks: p.tracks.clone() });
                    self.held(1, |a| a.list = list);
                }
            }
            // Its playlist was deleted; only a list on screen has to give way.
            None if self.mode == Mode::List => self.open_list(0),
            None => self.open = 0,
        }
        self.fix(1);
    }

    fn own_changed(&mut self) {
        self.cmds.push(Cmd::SaveLists);
        self.show_own();
    }

    fn open_own(&mut self, id: u64) {
        if let Some(i) = self.shelves.iter().position(|f| f.id == ListId::Own(id)) {
            self.open_list(i);
            self.go(1);
        }
    }

    fn put_into(&mut self, id: u64, mut tracks: Vec<Track>) {
        if self.pod_out(&mut tracks) {
            return;
        }
        let Some(name) = self.own.get(id).map(|p| p.name.clone()) else { return };
        let all = tracks.len();
        let new = self.own.add_all(id, &tracks);
        self.own_changed();
        let (n, title) = (new.len(), tracks.first().map(|t| cut(&t.title, 40)).unwrap_or_default());
        self.say(match (all, n) {
            (1, 1) => format!("Put {title} into {name}."),
            (1, _) => format!("{title} is already in {name}."),
            (_, 0) => format!("All of them are already in {name}."),
            _ => format!("Put {} into {name}. Press u to undo.", count(n, "song")),
        });
        if n > 0 {
            self.undo.push(Step::Put(id, new));
        }
    }

    /// The line at the top was filled in.
    fn answered(&mut self, a: Ask, text: String) {
        match a {
            Ask::Cookies => self.youtube_in(Login::File(PathBuf::from(text))),
            Ask::Import if self.work.is_some() => self.say("Another playlist is still being worked on. Press O to stop it."),
            Ask::Import => {
                self.close_all();
                self.work = Some("Reading the file...".into());
                self.cmds.push(Cmd::Import(PathBuf::from(text)));
            }
            Ask::NewList => {
                let id = self.own.create(&text);
                let songs = std::mem::take(&mut self.adding);
                if !songs.is_empty() {
                    self.close_overlay();
                    self.put_into(id, songs);
                } else {
                    self.own_changed();
                    self.open_own(id);
                    self.say("The playlist is ready. Now fill it with songs.");
                }
            }
            Ask::Rename => {
                if let Some(id) = self.own_open().map(|p| p.id) {
                    self.own.rename(id, &text);
                    self.own_changed();
                }
            }
            Ask::Folder | Ask::SaveDir | Ask::SaveName => self.page_answer(a, text),
            Ask::Tube => self.tube_search(text),
            Ask::RoomCode | Ask::RoomAddress | Ask::RoomName => self.together_answer(a, text),
            Ask::ClientId(s) => match link::check(s, &text) {
                Err(e) => self.warn(e),
                Ok(()) if s == Service::YouTube => {
                    self.client = text;
                    self.ask(Ask::ClientSecret);
                }
                Ok(()) => self.start_link(s, link::App { id: text, secret: String::new() }),
            },
            Ask::ClientSecret => {
                let id = std::mem::take(&mut self.client);
                self.start_link(Service::YouTube, link::App { id, secret: text });
            }
            Ask::Describe => self.described_as(text),
            Ask::Artist => self.follow_named(text),
            Ask::ScrobbleToken | Ask::ScrobbleKey | Ask::ScrobbleSecret => self.scrobble_answer(a, text),
            Ask::Smart(w) => self.smart_answer(w, text),
            Ask::Podcast => self.pod_typed(&text),
        }
    }

    fn start_link(&mut self, s: Service, app: link::App) {
        self.cmds.push(Cmd::Link(s, app));
        self.say("Your browser is opening. Allow TermiPlay there, then come back.");
    }

    fn job(&mut self, j: Job) {
        self.held(0, |a| a.job_now(j));
    }

    fn job_now(&mut self, j: Job) {
        match j {
            Job::NewList => self.ask(Ask::NewList),
            Job::ImportList => self.ask(Ask::Import),
            Job::Into(id) => {
                let songs = std::mem::take(&mut self.adding);
                self.close_overlay();
                if !songs.is_empty() {
                    self.put_into(id, songs);
                }
            }
            Job::FromQueue => {
                let songs = self.in_queue();
                if songs.is_empty() {
                    return self.say("Up next is empty. Play or add a song first.");
                }
                let name = self.queue.context.as_ref().map_or("Up next".into(), |c| c.list.name.clone());
                self.make(&name, &songs, 0);
            }
            Job::ReuseFor(to) => {
                self.copy_to = to;
                self.overlay(Mode::Reuse);
            }
            Job::Reuse(i) => self.reuse(i),
            Job::SignIn(_) if self.mode == Mode::Accounts => self.go(1),
            Job::SignIn(_) => self.overlay(Mode::Accounts),
            Job::CopyList => {
                let p = self.as_playlist();
                let name = self.copy_name(&p.name);
                self.close_overlay();
                self.make(&name, &p.tracks, 0);
            }
            Job::PutAll => {
                let songs = self.list.tracks.clone();
                self.close_all();
                self.adding = songs;
                self.overlay(Mode::AddTo);
            }
            Job::Rename => {
                let name = self.own_open().map(|p| p.name.clone()).unwrap_or_default();
                self.ask(Ask::Rename);
                self.path = name;
            }
            Job::DeleteList => {
                if let Some((at, p)) = self.own_open().map(|p| p.id).and_then(|id| self.own.remove(id)) {
                    self.offline_removed(p.id);
                    self.close_all();
                    self.say(format!("Deleted {}. Press u to undo.", cut(&p.name, 40)));
                    self.undo.push(Step::List(at, p));
                    self.cmds.push(Cmd::SaveLists);
                    let note = self.msg.clone();
                    self.show_own();
                    self.say(note);
                }
            }
            Job::Export(_) | Job::Carry(_) | Job::Upload(_) if self.list.tracks.is_empty() => self.say("This list has no songs yet."),
            Job::Export(f) => {
                let p = self.as_playlist();
                self.cmds.push(Cmd::Export(p, f));
            }
            Job::Carry(_) | Job::Upload(_) if self.work.is_some() => self.say("Another playlist is still being worked on."),
            Job::Carry(Service::Spotify) | Job::Upload(Service::Spotify) if !self.spotify_in() && self.list.tracks.iter().any(|t| t.service != Service::Spotify) => self.say("Sign in to Spotify first, so its songs can be found. Press i."),
            Job::Carry(s) => {
                self.work = Some(format!("Finding the songs on {}...", s.name()));
                let p = self.as_playlist();
                self.cmds.push(Cmd::Carry(p, s));
            }
            Job::Upload(s) if !self.linked[slot(s)] => self.overlay(Mode::Link(s)),
            Job::Upload(s) => {
                self.work = Some(format!("Saving to {}...", s.name()));
                let p = self.as_playlist();
                self.cmds.push(Cmd::Upload(p, s));
            }
            Job::Repair | Job::ShowBroken | Job::GoOn | Job::SwapAll | Job::SwapOne(_) | Job::KeepAll | Job::UseCopy(_) => self.mend_job(j),
            Job::StopWork => {
                self.stop_check();
                self.work = None;
                self.cmds.push(Cmd::StopWork);
                self.fix(1);
                self.say("Stopped.");
            }
            Job::Linking(s) => self.overlay(Mode::Link(s)),
            Job::LinkPage(s) => self.cmds.push(Cmd::Page(s)),
            Job::LinkId(s) => self.ask(Ask::ClientId(s)),
            Job::Unlink(s) => {
                self.linked[slot(s)] = false;
                self.cmds.push(Cmd::Unlink(s));
                self.say(format!("{} is no longer linked.", s.name()));
            }
            Job::OpenLink => {
                if let Some(id) = self.link() {
                    self.open_link(id);
                }
            }
            Job::AllSongs => {
                self.all = !self.all;
                self.fix(0);
            }
            Job::ResetEq => self.eq_reset(),
            Job::AddLink => {
                self.text.clear();
                self.open_search();
                self.say("Paste a link into the search box: ctrl+V, or the right mouse button.");
            }
            Job::SpotifyIn => {
                self.accounts[0] = Account::Busy;
                self.cmds.push(Cmd::SignIn(Service::Spotify, None));
                self.say("Your browser is opening. Sign in to Spotify there, then come back.");
            }
            Job::SpotifyOut => {
                self.accounts[0] = Account::Out;
                self.shelve(Service::Spotify, Vec::new());
                // Its page shows songs of the account.
                (self.homes[0], self.homing[0]) = (None, false);
                self.cmds.push(Cmd::SignOut(Service::Spotify));
                self.say("Signed out of Spotify.");
            }
            Job::YouTubeIn => {
                self.accounts[1] = Account::Busy;
                self.tube_forget();
                self.cmds.push(Cmd::SignIn(Service::YouTube, None));
                self.say("A browser window is opening. Sign in there, then close that window.");
            }
            Job::YouTubeFile => {
                self.ask(Ask::Cookies);
            }
            Job::YouTubeOut => {
                self.accounts[1] = Account::Out;
                self.set.youtube = None;
                self.shelve(Service::YouTube, Vec::new());
                self.tube_forget();
                self.cmds.extend([Cmd::SignOut(Service::YouTube), Cmd::Save]);
                // An answer that is still on its way belongs to the account and never comes.
                self.homing[1] = false;
                // The accounts lie over the page that was open, and it waits for its songs again. It is asked for after signing out, or this answer wouldn't come either.
                if self.page == Page::YouTube && !self.set.tube.all {
                    self.ask_front(Service::YouTube);
                }
                self.say("YouTube account disconnected. Search and playing still work.");
            }
            Job::Density => {
                self.set.roomy = !self.set.roomy;
                self.cmds.push(Cmd::Save);
                (0..3).for_each(|p| self.fix(p));
            }
            Job::AppleIn | Job::AppleOut => self.apple_job(j == Job::AppleIn),
            Job::Together(n) => self.together_job(n),
            Job::Hearing(j) => self.hear_job(j),
            Job::Follow(j) => self.follow_job(j),
            j => self.page_job(j),
        }
        self.fix(1);
    }

    fn youtube_in(&mut self, l: Login) {
        self.accounts[1] = Account::Busy;
        self.tube_forget();
        self.cmds.push(Cmd::SignIn(Service::YouTube, Some(l)));
        self.say("Reading your YouTube login...");
    }

    fn submit(&mut self) {
        self.fresh = false;
        if let Typing::Line(a) = self.typing {
            let p = self.path.trim().trim_matches('"').to_string();
            self.typing = Typing::No;
            // A desktop client works without its secret, so that line may stay empty.
            if !p.is_empty() || a == Ask::ClientSecret {
                self.answered(a, p);
            }
            return;
        }
        let can = self.rows(1).get(self.sel[1]).is_some_and(|r| matches!(r, Row::Song(..) | Row::Do(Job::OpenLink | Job::Pod(_), ..))) || self.follow_typed();
        self.want = false;
        // Enter pressed before the song of a pasted link is here means that song.
        let can = can && !(self.link_song().is_some() && self.waiting());
        if can {
            self.typing = Typing::No;
            self.activate(1);
        } else if self.waiting() {
            self.want = true;
            // Don't wait for more typing.
            self.asked = self.asked.map(|_| f64::MIN);
            self.say("The first result will play when it arrives.");
        } else {
            self.say(if self.text.trim().is_empty() { "Type a song or artist first." } else { "Nothing to play. Change the search, or press esc to close it." });
        }
    }


    fn edit(&mut self, f: impl FnOnce(&mut String)) {
        if matches!(self.typing, Typing::Line(_)) {
            return f(&mut self.path);
        }
        if std::mem::take(&mut self.fresh) {
            self.text.clear();
        }
        f(&mut self.text);
        self.searched();
    }

    fn searched(&mut self) {
        self.want = false;
        self.seq += 1;
        self.found = Default::default();
        self.asked = Some(self.t);
        self.hinted = false;
        self.top();
    }

    /// Text that arrived all at once. It never runs commands: outside the search box it becomes a search.
    pub fn paste(&mut self, s: &str) {
        if self.end_test() {
            return;
        }
        self.hush();
        // A file dropped on the window arrives as its path.
        if let Some(v) = pages::paths(s).filter(|_| !matches!(self.typing, Typing::Line(_)) && !self.small()) {
            self.say("Opening what you dropped...");
            return self.cmds.push(Cmd::Dropped(v));
        }
        if pages::has_path(s) && !matches!(self.typing, Typing::Line(_)) {
            return self.warn("That couldn't be opened. Drop files from a drive of this PC, or fewer at once.");
        }
        if let Some(l) = bring::links(s).filter(|_| !matches!(self.typing, Typing::Line(_)) && !self.small()) {
            let (l, left) = l;
            if l.len() < 2 {
                let Some(u) = l.first() else { return self.say("Paste the songs of a playlist, or one link at a time.") };
                return self.paste(&format!("https://open.spotify.com/track/{}", u.rsplit(':').next().unwrap_or("")));
            }
            if self.work.is_some() {
                return self.say("Another playlist is still being worked on. Press O to stop it.");
            }
            let songs = bring::pasted(l, self.own.all.iter().flat_map(|p| &p.tracks).chain(&self.library.saved));
            self.close_all();
            self.work = Some(format!("Bringing in {}...", count(songs.len(), "song")));
            return self.cmds.push(Cmd::Links(songs, left));
        }
        // Half an address leads nowhere.
        if s.trim().chars().count() > 400 && !s.trim().contains(char::is_whitespace) && s.contains("://") {
            return self.warn("This address is longer than 400 characters, so it can't be used here.");
        }
        let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(400).collect();
        let s = s.trim();
        if s.is_empty() || self.small() {
            return;
        }
        if matches!(self.typing, Typing::Line(_)) {
            self.path.extend(s.chars().take(400usize.saturating_sub(self.path.chars().count())));
            return;
        }
        let link = Self::linked(s);
        if self.typing == Typing::No || link {
            self.open_search();
            self.fresh = true; // takes the place of what was there
        }
        self.edit(|t| t.extend(s.chars().take(400usize.saturating_sub(t.chars().count()))));
        if link {
            self.asked = self.asked.map(|_| f64::MIN);
        }
    }

    fn typed(&mut self, k: Key) {
        self.hush();
        match k {
            Key::Esc => self.back(),
            Key::Enter => self.submit(),
            Key::Up | Key::Down if self.typing == Typing::Search => {
                self.fresh = false;
                self.step(1, if k == Key::Up { -1 } else { 1 });
            }
            Key::PageUp | Key::PageDown if self.typing == Typing::Search => self.page(1, k == Key::PageDown),
            Key::Tab => {
                self.typing = Typing::No;
                self.fresh = false;
            }
            Key::Ctrl('u') => self.edit(String::clear),
            Key::Ctrl('w') => self.edit(|t| {
                let cut = t.trim_end().rfind(' ').map_or(0, |i| i + 1);
                t.truncate(cut);
            }),
            Key::Backspace => self.edit(|t| {
                let cut = t.grapheme_indices(true).next_back().map_or(0, |(i, _)| i);
                t.truncate(cut);
            }),
            Key::Char(c) if !c.is_control() => self.edit(|t| {
                if t.len() < 400 {
                    t.push(c);
                }
            }),
            _ => {}
        }
    }

    fn page(&mut self, p: usize, down: bool) {
        let per = self.rows(p).iter().filter(|r| matches!(r, Row::Song(..))).map(|r| self.height(r)).max().unwrap_or(1);
        let n = (self.lines(p) / per).saturating_sub(1).max(1) as isize;
        self.step(p, if down { n } else { -n });
    }

    fn song(&self) -> Option<(Track, From)> {
        match self.rows(self.focus).get(self.sel[self.focus]) {
            Some(Row::Song(t, f)) => Some(((*t).clone(), *f)),
            _ => None,
        }
    }

    /// A song started; say once where Spotify's songs come from.
    pub fn borrow(&mut self, yes: bool) {
        self.borrowed = yes;
        if yes && !std::mem::replace(&mut self.told, true) {
            self.say(if self.now().is_some_and(|t| t.service == Service::Apple) { "This is the YouTube version. Apple's own sound can't play here." } else { "This is the YouTube version. Spotify itself only plays here with Premium." });
        }
    }

    /// A media key works whatever is on screen, even while typing.
    pub fn media_key(&mut self, c: char) {
        self.ears_touched();
        self.end_test();
        match c {
            'n' => {
                self.misses = 0;
                self.advance_song(false);
            }
            _ => self.previous(),
        }
    }

    /// Play or pause for certain, also for a song that is still getting ready.
    pub fn set_playing(&mut self, on: bool) {
        self.ears_touched();
        self.play_or_not(on);
    }

    /// The same, when it isn't the user who wants it.
    fn play_or_not(&mut self, on: bool) {
        self.end_test();
        if self.room_pause(Some(!on)) {
            return;
        }
        if !on {
            // Similar songs that are still looked for don't start the music again.
            self.more = false;
            self.focus_stopped();
        }
        if let Some(p) = &mut self.pending {
            p.hold = !on;
            // The song before it may still be heard, or be left paused until the new one starts.
            if !on && self.sounding() {
                self.paused = true;
                self.cmds.push(Cmd::Pause(true));
            }
        } else if on != self.sounding() {
            self.toggle();
        }
    }

    /// Whether music is playing, or will as soon as it is ready.
    pub fn means_to_play(&self) -> bool {
        self.pending.as_ref().map_or(self.sounding(), |p| !p.hold)
    }

    pub fn jump(&mut self, at: f64) {
        self.ears_touched();
        self.end_test();
        self.seek(at);
    }

    pub fn key(&mut self, k: Key) {
        self.ears_touched();
        if self.hear_key(k) {
            return;
        }
        if k == Key::Ctrl('c') {
            self.quit = true;
            return;
        }
        if self.small() && !matches!(k, Key::Char(' ' | 'n' | 'p' | 'q' | 'm')) {
            return;
        }
        self.carry = None;
        if self.typing != Typing::No {
            return self.typed(k);
        }
        let k = if k == Key::Char('+') { Key::Char('=') } else { k };
        if self.wide && matches!(k, Key::Up | Key::Down | Key::Left | Key::Right | Key::Enter | Key::Tab | Key::BackTab | Key::PageUp | Key::PageDown | Key::Home | Key::End | Key::Delete | Key::Char('j' | 'k' | 'h' | 'l' | 'a' | 'A' | 'x' | 'J' | 'K' | 'g' | 'G' | 'c' | 'f')) {
            return;
        }
        // The second enter of two, on a row that wasn't there for the first. What the first one did stays told.
        if k == Key::Enter && (self.focus == 1 && self.settling() || self.focus_twice()) {
            return;
        }
        let asked = self.ask == Some(k);
        self.hush();
        if self.room_key(k) {
            return;
        }
        let p = self.focus;
        let in_eq = p == 1 && self.mode == Mode::Equalizer;
        if p == 1 && self.mode == Mode::Surround {
            if let Some(Row::Sur(r)) = self.rows(1).get(self.sel[1]) {
                let r = *r;
                if self.placing && r == SurRow::Map {
                    let s = self.set.surround.spots[self.spot];
                    let (x, y) = match k {
                        Key::Left | Key::Char('h') => (-0.1, 0.0),
                        Key::Right | Key::Char('l') => (0.1, 0.0),
                        Key::Up | Key::Char('k') => (0.0, 0.1),
                        Key::Down | Key::Char('j') => (0.0, -0.1),
                        _ => (0.0, 0.0),
                    };
                    if (x, y) != (0.0, 0.0) {
                        return self.place_spot(s.x + x, s.y + y);
                    }
                }
                self.placing &= matches!(k, Key::Enter);
                match k {
                    Key::Left | Key::Char('h') if !matches!(r, SurRow::Kind(_) | SurRow::Map) => return self.surround_change(r, -1, None),
                    Key::Right | Key::Char('l') if !matches!(r, SurRow::Kind(_) | SurRow::Map) => return self.surround_change(r, 1, None),
                    _ => {}
                }
            }
        }
        if let (1, Key::Left | Key::Right | Key::Char('h' | 'l')) = (p, k) {
            if let Some(&Row::Set(r)) = self.rows(1).get(self.sel[1]).filter(|r| matches!(r, Row::Set(s) if App::steps(*s))) {
                return self.set_change(r, if matches!(k, Key::Left | Key::Char('h')) { -1 } else { 1 });
            }
        }
        if let (1, Key::Left | Key::Right | Key::Char('h' | 'l'), Some(Row::Tube(tube::TubeRow::Switch))) = (p, k, self.rows(1).get(self.sel[1])) {
            let all = matches!(k, Key::Right | Key::Char('l'));
            if all != self.set.tube.all {
                return self.tube_switch(all);
            }
        }
        let eq_row = || match self.rows(1).get(self.sel[1]) {
            Some(Row::Eq(r)) if in_eq => Some(*r),
            _ => None,
        };
        // On the left, the arrows fold a group of playlists in and out.
        if let (0, Key::Left | Key::Right, Some(&Row::Fold(g))) = (p, k, self.rows(0).get(self.sel[0])) {
            if self.is_closed(g) == (k == Key::Right) {
                return self.toggle_group(g);
            }
        }
        match k {
            Key::Ctrl('e') => self.open_search(),
            Key::Char('P') => match self.rows(p).get(self.sel[p]) {
                Some(&Row::Shelf(n)) => self.play_shelf(n),
                _ if self.mode == Mode::List => self.play_open(),
                _ => self.say("Select a playlist first."),
            },
            Key::Up | Key::Char('k') => self.step(p, -1),
            Key::Down | Key::Char('j') => self.step(p, 1),
            Key::Left | Key::Char('h') => match eq_row() {
                Some(r) => self.eq_change(r, -1, None),
                None => self.go(p.saturating_sub(1)),
            },
            Key::Right | Key::Char('l') => match eq_row() {
                Some(r) => self.eq_change(r, 1, None),
                None => self.go((p + 1).min(2)),
            },
            Key::PageUp => self.page(p, false),
            Key::PageDown => self.page(p, true),
            Key::Home | Key::Char('g') => self.step(p, isize::MIN / 2),
            Key::End | Key::Char('G') => self.step(p, isize::MAX / 2),
            Key::Tab => self.go((1..3).map(|i| (p + i) % 3).find(|q| !self.shut(*q)).unwrap_or(1)),
            Key::BackTab => self.go((1..3).map(|i| (p + 3 - i) % 3).find(|q| !self.shut(*q)).unwrap_or(1)),
            Key::Char('R') => self.renew(),
            Key::Char('{') => self.fold(0),
            Key::Char('}') => self.fold(2),
            Key::Enter => self.activate(p),
            Key::Esc => self.back(),
            Key::Char(c @ '1'..='3') => {
                if std::mem::take(&mut self.wide) {
                    self.turn();
                }
                self.go(c as usize - '1' as usize);
            }
            Key::Char(' ') => self.toggle(),
            Key::Char('n') => {
                self.misses = 0;
                self.advance_song(false);
            }
            Key::Char('p') => self.previous(),
            Key::Char('/') if self.tube_open() => self.ask(Ask::Tube),
            Key::Char('/') if self.pod_page() => self.ask(Ask::Podcast),
            Key::Char(c @ ('o' | 'f' | 'B' | 'd')) if self.pod_stays(c) => {}
            Key::Char('/') => self.open_search(),
            Key::Char('w') => self.find_playing(),
            Key::Char('t') => self.overlay(Mode::Themes),
            Key::Char('v') => {
                if self.effects_on() {
                    self.overlay(Mode::Visualizers);
                }
            }
            Key::Char(c @ ('V' | 'b')) => {
                if self.effects_on() {
                    let n = vis::NAMES.len();
                    self.show_vis((self.vis + if c == 'V' { 1 } else { n - 1 }) % n);
                    self.set.visualizer = vis::NAMES[self.vis].0.into();
                    if self.mode == Mode::Visualizers {
                        self.sel[1] = self.vis;
                        self.fix(1);
                    }
                    self.cmds.push(Cmd::Save);
                }
            }
            Key::Char('z') => {
                if self.wide || self.effects_on() {
                    self.wide = !self.wide;
                    self.turn();
                }
            }
            Key::Char('e') => self.next_effects(),
            Key::Char('?') => self.overlay(Mode::Help),
            Key::Char('i') => self.overlay(Mode::Accounts),
            Key::Char('E') => self.overlay(Mode::Equalizer),
            Key::Char('S') => self.overlay(Mode::Surround),
            Key::Char('y') => self.karaoke(),
            Key::Char('O') => self.overlay(Mode::Manage),
            Key::Char('C') => self.show_together(),
            Key::Char('B') => self.find_best(),
            Key::Char('X') => self.loop_key(),
            Key::Char('Y') if self.as_it_is() => {}
            Key::Char('Y') => self.overlay(Mode::Practice),
            Key::Char('N') => self.overlay(Mode::Focus),
            Key::Char('F') => self.next_mode(),
            Key::Char('U') => {
                self.overlay(Mode::Buds);
                if self.mode == Mode::Buds {
                    self.cmds.push(Cmd::Buds(crate::buds::link::Order::Again));
                }
            }
            Key::Char('o') => match self.song() {
                Some((t, _)) => {
                    self.adding = vec![t];
                    self.overlay(Mode::AddTo);
                }
                None => self.say("Select a song first."),
            },
            Key::Char('W') => self.describe(),
            Key::Char('M') => match self.song().map(|s| s.0).or_else(|| self.now().cloned()) {
                Some(t) if t.service == Service::YouTube => self.open_link(ListId::YouTube(format!("RD{}", t.id))),
                Some(_) => self.say("Mixes are made from YouTube songs. Choose one of those."),
                None => self.say("Select a song first."),
            },
            Key::Char('T') => {
                let left = |a: f64| ((a - self.t) / 60_000.0).round() as i32;
                let (to, m) = match self.sleep {
                    None => (Some(Sleep::AfterSong), "The music stops after this song. Press T again for a timer.".to_string()),
                    Some(Sleep::AfterSong) => (Some(Sleep::At(self.t + 15.0 * 60_000.0)), "The music stops in 15 minutes.".into()),
                    Some(Sleep::At(a)) if left(a) <= 15 => (Some(Sleep::At(self.t + 30.0 * 60_000.0)), "The music stops in 30 minutes.".into()),
                    Some(Sleep::At(a)) if left(a) <= 30 => (Some(Sleep::At(self.t + 60.0 * 60_000.0)), "The music stops in 60 minutes.".into()),
                    _ => (None, "The sleep timer is off.".into()),
                };
                self.sleep = to;
                self.say(m);
            }
            Key::Char('D') => self.job(Job::Density),
            Key::Char('d') if self.focus == 1 && matches!(self.rows(1).get(self.sel[1]), Some(Row::Save(_))) => {
                let Some(&Row::Save(i)) = self.rows(1).get(self.sel[1]) else { return };
                if let Some((t, list)) = self.items.get(i).map(|i| (i.track.clone(), i.list.clone())) {
                    self.save_songs(vec![t], &list);
                }
            }
            Key::Char('d') => match self.song().map(|s| s.0).or_else(|| self.now().cloned()) {
                Some(t) => self.save_songs(vec![t], ""),
                None => self.say("Select a song first."),
            },
            Key::Char('L') => self.overlay(Mode::Lyrics),
            Key::Char('H') => self.show_page(Page::Home),
            Key::Char(c @ ('[' | ']')) => {
                let n = PAGES.len();
                let i = self.page as usize;
                // From a list or an overlay, back to its own page first.
                let to = if matches!(self.mode, Mode::Page(_)) { (i + if c == ']' { 1 } else { n - 1 }) % n } else { i };
                self.show_page(PAGES[to].0);
            }
            Key::Char('s') => {
                let on = self.held(0, |a| a.queue.toggle_shuffle());
                self.say(if on { "Shuffle on. The rest of the list is in a new order." } else { "Shuffle off." });
            }
            Key::Char('r') => {
                let r = self.queue.cycle_repeat();
                self.say(match r {
                    Repeat::Off => "Repeat off.",
                    Repeat::Song => "Repeating this song.",
                    Repeat::List => "Repeating the whole list.",
                });
                self.fix(0);
            }
            Key::Char(',') => self.seek(self.at - self.hops().0),
            Key::Char('.') => self.seek(self.at + self.hops().1),
            Key::Char('-') => self.volume(self.set.volume as i32 - 5),
            Key::Char('=') => self.volume(self.set.volume as i32 + 5),
            Key::Char('m') => {
                self.muted = !self.muted;
                self.send_volume();
                let m = if self.muted { "Muted. Press m for sound.".into() } else { format!("Volume {}%.", self.set.volume) };
                self.say(m);
            }
            Key::Char('u') => self.undo(),
            Key::Char('c') => match self.held(0, |a| a.queue.clear()) {
                0 => self.say("There is nothing to clear."),
                n => {
                    self.queue_step();
                    self.say(format!("Cleared {}. Press u to undo.", count(n, "added song")));
                }
            },
            Key::Char(c @ ('a' | 'A')) => match self.song() {
                Some((t, _)) if p == 1 => self.add(&t, c == 'A'),
                Some(_) => self.say("That song is already in the queue."),
                None => self.say("Select a song first."),
            },
            Key::Char('f') => match self.song() {
                Some((t, _)) => self.keep(&t),
                None => self.say("Select a song first."),
            },
            Key::Char('x') | Key::Delete if p == 1 && matches!(self.rows(1).get(self.sel[1]), Some(Row::Save(_))) => {
                if let Some(&Row::Save(i)) = self.rows(1).get(self.sel[1]) {
                    self.drop_item(i);
                }
            }
            Key::Char('x') | Key::Delete if self.leave_out() || self.follow_drop() || self.smart_drop() || self.pod_x() => {}
            Key::Char('x') | Key::Delete => match self.song() {
                Some((t, From::Recent(_) | From::Most(_))) => {
                    self.history.forget(&t);
                    self.show_history();
                    self.cmds.push(Cmd::SaveHistory);
                    self.say(format!("{} is out of the history.", cut(&t.title, 40)));
                }
                Some((t, From::List(_))) if self.mode == Mode::List && self.shelves[self.open].id == ListId::Downloads => {
                    self.offline_off(&t);
                    self.downloads.retain(|d| d.0 != t);
                    self.refresh(ListId::Downloads);
                    self.cmds.push(Cmd::SaveDownloads);
                    self.say(format!("{} is off the list. Its file stays in the folder.", cut(&t.title, 40)));
                }
                Some((_, From::Added(u))) => self.remove(u),
                Some((t, From::List(i))) if self.own_open().is_some() => {
                    let id = self.own_open().map_or(0, |p| p.id);
                    self.undo.push(Step::Song(id, i, t.clone()));
                    self.own.drop_song(id, i);
                    self.own_changed();
                    self.say(format!("Took {} out. Press u to undo.", cut(&t.title, 40)));
                }
                _ => self.say("Songs can be removed from Up next and from your own playlists."),
            },
            Key::Char(c @ ('J' | 'K')) => {
                let d = if c == 'J' { 1 } else { -1 };
                let own = self.own_open().map(|p| p.id).filter(|_| p == 1 && self.mode == Mode::List);
                if p == 0 {
                    self.swap(d)
                } else if let (Some(id), Some((_, From::List(i)))) = (own, self.song()) {
                    if let Some(to) = self.own.shift(id, i, d) {
                        self.own_changed();
                        self.sel[1] = to;
                        self.fix(1);
                    }
                } else { self.say("Songs are moved in Up next. Press 1 to go there.") }
            }
            Key::Char('q') => {
                let saving = self.items.iter().filter(|i| busy(&i.state)).count();
                let work = self.work.as_deref().map(|w| match w.split(' ').next() {
                    Some("Saving") => "",
                    Some("Checking") => "check",
                    Some("Reading" | "Bringing") => "import",
                    _ if w.starts_with("Looking up") => "import",
                    _ if w.starts_with("Looking for") => "check",
                    _ => "search",
                });
                if asked || (self.paused && saving == 0 && work.is_none()) {
                    self.quit = true;
                } else if let Some(w) = work {
                    self.say(match w {
                        _ if saving > 0 => "Songs are still being saved, and other work runs. Press q again to quit.".into(),
                        "" => "Only part is saved so far. It can be started again. Press q again to quit.".into(),
                        w => format!("The running {w} is lost, but can start again. Press q again to quit."),
                    });
                    self.ask = Some(k);
                } else if saving > 0 {
                    self.say(format!("{} still being saved. Press q again to quit anyway.", if saving == 1 { "A song is".into() } else { format!("{saving} songs are") }));
                    self.ask = Some(k);
                } else {
                    self.say("Music is playing. Press q again to quit.");
                    self.ask = Some(k);
                }
            }
            _ => {}
        }
    }

    fn effects_on(&mut self) -> bool {
        if self.set.effects == "off" {
            self.say("Effects are off. Press e to turn them on.");
        }
        self.set.effects != "off"
    }

    fn next_effects(&mut self) {
        let (to, m) = match self.set.effects.as_str() {
            "full" => ("calm", "Effects: calm. Short feedback only, and a slower visualizer."),
            "calm" => ("off", "Effects: off. Nothing moves except the time."),
            _ => ("full", "Effects: full."),
        };
        self.set.effects = to.into();
        if to == "off" {
            self.wide = false;
            if self.mode == Mode::Visualizers {
                self.close_overlay();
            }
        }
        self.cmds.push(Cmd::Save);
        self.say(m);
    }

    // ---- mouse ----

    /// A click on something: what, and how far along it from 0 to 1.
    pub fn click(&mut self, act: Act, along: f32) {
        self.ears_touched();
        if self.hear_click(act) {
            return;
        }
        if matches!(act, Act::Pick(1, _) | Act::Start(1, _) | Act::Button(1, _)) && self.settling() {
            return;
        }
        let again = self.clicked.1 == Some(act) && self.t - self.clicked.0 < 450.0;
        self.clicked = (self.t, Some(act));
        if !matches!(act, Act::Key(_)) {
            self.hush();
        }
        match act {
            Act::Key(k) => {
                if self.typing != Typing::No && !matches!(k, Key::Esc | Key::Enter | Key::Ctrl(_) | Key::Tab) {
                    self.typing = Typing::No;
                }
                self.key(k);
            }
            Act::Search => {
                if self.typing == Typing::Search { self.fresh = false } else { self.open_search() }
            }
            Act::Focus(p) => self.go(p),
            Act::Page(p) => self.show_page(p),
            Act::Line(i) => self.go_to_line(i),
            Act::Offline => self.offline_job(offline::OfflineJob::Page),
            Act::Cancel => self.cancel(),
            Act::Seek => {
                if let Some(s) = self.now().map(|t| t.secs as f64) {
                    self.seek(along as f64 * s);
                }
            }
            Act::Volume => self.volume((along * MAX_VOLUME as f32 / 5.0).round() as i32 * 5),
            Act::Move(d) => self.swap(d),
            Act::Pick(p, i) | Act::Start(p, i) | Act::Button(p, i) => {
                self.go(p);
                if self.sel[p] != i {
                    self.leave(p);
                }
                self.sel[p] = i;
                if p == 1 {
                    self.try_out();
                }
                match act {
                    Act::Button(..) if again => {} // a double click counts once
                    Act::Button(1, i) if matches!(self.rows(1).get(i), Some(Row::Save(_))) => {
                        if let Some(&Row::Save(n)) = self.rows(1).get(i) {
                            self.drop_item(n);
                        }
                    }
                    Act::Button(1, _) if self.follow_drop() => {}
                    Act::Button(..) if self.smart_cut() => {}
                    Act::Button(..) => match self.song() {
                        Some((_, From::Added(u))) => self.remove(u),
                        Some((t, _)) => self.add(&t, false),
                        None => {}
                    },
                    Act::Start(..) => match self.rows(p).get(i) {
                        Some(&Row::Shelf(n)) if p == 0 => self.play_shelf(n),
                        _ => self.activate(p),
                    },
                    _ => {
                        let one = !matches!(self.rows(p).get(i), Some(Row::Song(..) | Row::Eq(_) | Row::Save(_) | Row::Sur(SurRow::Map | SurRow::Spot | SurRow::Motion | SurRow::Amount | SurRow::Turn | SurRow::Distance | SurRow::Echo | SurRow::Tone | SurRow::Bass)));
                        if one || (again && self.song().is_some()) {
                            self.activate(p);
                        }
                    }
                }
            }
            Act::Map(line, of) => {
                let (x, y) = (along * 2.0 - 1.0, 1.0 - (line as f32 + 0.5) / of.max(1) as f32 * 2.0);
                // A new press takes the nearest sound; while dragging, the same one moves on.
                if !self.dragging {
                    let at = crate::spatial::places(&self.set.surround, self.room_clock);
                    self.spot = (0..at.len()).min_by(|&a, &b| (at[a].0 - x).hypot(at[a].1 - y).total_cmp(&(at[b].0 - x).hypot(at[b].1 - y))).unwrap_or(0);
                    self.dragging = true;
                    return;
                }
                self.place_spot(x, y);
            }
            Act::Step(i, d) => self.eq_click(i, d, None),
            Act::Slide(i) => self.eq_click(i, 0, Some(along)),
        }
    }

    fn eq_click(&mut self, i: usize, d: i32, to: Option<f32>) {
        self.go(1);
        self.sel[1] = i;
        if let Some(&Row::Sur(r)) = self.rows(1).get(i) {
            return self.surround_change(r, d, to);
        }
        if let Some(&Row::Set(r)) = self.rows(1).get(i) {
            return self.set_change(r, d);
        }
        if let Some(Row::Tube(tube::TubeRow::Switch)) = self.rows(1).get(i) {
            return self.tube_switch(d > 0);
        }
        if let Some(&Row::Eq(r)) = self.rows(1).get(i) {
            self.eq_change(r, d, to);
        }
    }

    /// The wheel: volume over the player, otherwise the pane under the pointer.
    pub fn wheel(&mut self, x: usize, y: usize, down: bool) {
        if self.end_test() {
            return;
        }
        if self.small() {
            return;
        }
        if y >= self.player_top() {
            return self.volume(self.set.volume as i32 + if down { -5 } else { 5 });
        }
        if self.wide {
            return;
        }
        let mut at = 0;
        for (p, w) in self.slots() {
            if x < at + w {
                return self.scroll(p, if down { 3 } else { -3 });
            }
            at += w + 1;
        }
    }

    // ---- news from the rest of the program ----

    pub fn hear(&mut self, e: Event) {
        self.held(0, |a| a.hear_now(e));
    }

    fn hear_now(&mut self, e: Event) {
        match e {
            Event::Started(t) => {
                let Some(p) = self.pending.take_if(|p| p.track == t) else { return };
                self.scrobble_back(p.pick.as_ref().and_then(Pick::uid), &t);
                let anew = self.pod_starts(&t, p.at);
                self.room_song_is_back(p.pick.as_ref());
                let replaces = p.pick.as_ref().is_some_and(|k| self.queue.replaces(k));
                let skipped = self.held(0, |a| p.pick.map_or(0, |k| a.queue.commit(k)));
                if replaces {
                    self.queue_step();
                    self.say("Playing what you described. Press u to go back to what played before.");
                }
                // Songs from the quick answers learn their length when they start.
                if let Some(n) = self.queue.now.as_mut().filter(|n| n.track.secs == 0 || (t.service == Service::Podcast && t.secs > 0)) {
                    n.track.secs = t.secs;
                }
                self.loaded = true;
                self.ended = false;
                self.over = false;
                self.paused = p.hold;
                self.at = p.at;
                self.scrobble_start(&t, p.at);
                self.practice.part = None;
                self.part_again(&t);
                self.misses = 0;
                self.changed = self.t;
                if p.hold {
                    self.cmds.push(Cmd::Pause(true));
                }
                if skipped > 0 {
                    self.queue_step();
                    self.say(format!("Skipped {}. Press u to undo.", count(skipped, "song")));
                }
                self.prep = None;
                if p.at == 0.0 && self.set.visualizer_turns == "song" {
                    self.turn_vis();
                }
                if p.at == 0.0 || self.lyrics.is_none() || anew {
                    self.fresh_song(&t);
                }
                self.tint_song(&t);
                self.cmds.push(Cmd::Cover(t));
            }
            Event::Failed(t, why, gone) => {
                if gone {
                    self.failed.insert(t.id.clone());
                }
                if self.prep.as_ref().is_some_and(|p| p.0 == t) {
                    self.prep = Some((t.clone(), Ready::No));
                }
                let Some(p) = self.pending.take_if(|p| p.track == t) else {
                    // The song that is playing broke off.
                    if self.now() == Some(&t) && self.loaded {
                        self.pod_mark();
                        self.loaded = false;
                        self.paused = true;
                        self.practice.part = None;
                        self.warn(format!("{why} Press space to try again."));
                    }
                    return;
                };
                self.misses += 1;
                let title = cut(&t.title, 30);
                if let Some(l) = self.whole.take().filter(|_| gone && self.misses < 4) {
                    self.play_all(l);
                    self.still_held(p.hold);
                    return self.warn(format!("Skipped {title}. {why}"));
                }
                // Carry on past a broken song, but not for ever.
                if p.auto && gone && self.misses < 4 {
                    self.advance_song(true);
                    self.still_held(p.hold);
                    return self.warn(format!("Skipped {title}. {why}"));
                }
                // While songs fade into each other the one before still plays, and ends by itself.
                if p.auto && self.over {
                    self.paused = true;
                    self.loaded = false;
                    self.over = false;
                } else {
                    self.move_on(p.hold);
                }
                self.warn(format!("{title} didn't start. {why}"));
            }
            Event::Mixing(t, at) => self.mix_news(t, at),
            Event::Mixed(t) => self.mixed(t),
            Event::Scrobble(n) => self.scrobble_news(n),
            Event::Pod(n) => self.pod_news(n),
            Event::Buds(n) => self.buds_news(n),
            Event::Near(n) => self.near_news(n),
            Event::Prepared(t) => {
                if self.prep.as_ref().is_some_and(|p| p.0 == t) {
                    self.prep = Some((t, Ready::Yes));
                }
            }
            Event::Ended => {
                if self.pending.is_some() {
                    self.over = true;
                    return;
                }
                // The end of a song that was put away in the same moment.
                if !self.loaded {
                    return;
                }
                self.pod_ended();
                if self.sleep == Some(Sleep::AfterSong) {
                    self.sleep = None;
                    self.ended = true;
                    self.paused = true;
                    // With a skipped ending the sound isn't over yet.
                    self.cmds.push(Cmd::Pause(true));
                    self.say("Stopped after this song, as you asked.");
                    return self.sleep_won();
                }
                if self.queue.repeat == Repeat::Song {
                    self.at = 0.0;
                    self.talk = self.all_talk.clone();
                    self.scrobble_again();
                    self.cmds.push(Cmd::Seek(0.0));
                } else {
                    // True until the next song plays, however long that takes.
                    self.over = true;
                    self.ask_similar();
                    self.advance_song(true);
                }
            }
            Event::Hint(seq, v) => {
                if seq == self.seq && self.found[1].songs.is_none() && !v.is_empty() {
                    self.hear(Event::Found(seq, Service::YouTube, Ok(v)));
                    self.found[1].hint = true;
                }
            }
            Event::Found(seq, s, mut r) => {
                if seq != self.seq {
                    return;
                }
                // The quick answers stay where they are; the full ones fill in their lengths and follow below.
                let f = &mut self.found[slot(s)];
                if std::mem::take(&mut f.hint) {
                    if let Some(Ok(quick)) = f.songs.take() {
                        let more = r.unwrap_or_default();
                        let mut all: Vec<Track> = quick.iter().map(|q| more.iter().find(|m| *m == q).unwrap_or(q).clone()).collect();
                        all.extend(more.into_iter().filter(|m| !quick.contains(m)));
                        r = Ok(all);
                    }
                }
                let first = self.sel[1] == self.rows(1).iter().position(Row::can).unwrap_or(0);
                let put = |a: &mut App| a.found[slot(s)].songs = Some(r);
                if first {
                    put(self);
                    self.sel[1] = self.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap_or(0);
                    self.fix(1);
                } else {
                    self.held(1, put);
                }
                if self.want && (self.rows(1).iter().any(|r| matches!(r, Row::Song(..))) || !self.waiting()) {
                    self.submit();
                }
            }
            Event::Loaded(id, r) => {
                self.offline_loaded(&id, &r);
                let (mine, others) = std::mem::take(&mut self.copying).into_iter().partition(|c| c.id == id);
                self.copying = others;
                for c in Vec::from(mine) {
                    match &r {
                        Ok(l) if l.tracks.is_empty() => self.say(format!("{} has no songs.", cut(&c.name, 40))),
                        Ok(l) => self.copied(c, l.tracks.clone()),
                        Err(e) => self.warn(e.clone()),
                    }
                }
                if self.loading.as_ref() != Some(&id) {
                    return;
                }
                self.loading = None;
                match r {
                    Ok(mut l) => {
                        let linked = self.shelves[self.open].service.is_some() && self.shelves[self.open].name == "New playlist";
                        if linked {
                            let key = match &id {
                                ListId::Spotify(s) | ListId::YouTube(s) | ListId::Apple(s) => s.clone(),
                                _ => return,
                            };
                            self.shelves[self.open].name = l.name.clone();
                            self.library.playlists.push((key, l.name.clone()));
                            self.cmds.push(Cmd::Save);
                        } else {
                            l.name = self.shelves[self.open].name.clone();
                        }
                        l.from = id.key();
                        self.list = self.shared(l);
                    }
                    Err(e) => {
                        if self.shelves[self.open].service.is_some() && self.shelves[self.open].name == "New playlist" {
                            self.shelves.remove(self.open);
                            self.open = 0;
                            self.list = Arc::new(List { from: String::new(), name: "Playlist".into(), tracks: Vec::new() });
                        }
                        self.load_error = Some(e);
                    }
                }
                if self.mode == Mode::List {
                    self.top();
                    self.turn();
                }
                self.fix(0);
                self.fix(1);
                if self.start_all.take_if(|s| *s == id).is_some() && self.load_error.is_none() {
                    self.play_open();
                }
            }
            Event::Shelves(s, r) => match r {
                Ok(l) => self.shelve(s, l),
                Err(e) => self.warn(e),
            },
            Event::Account(Service::Apple, a) => self.apple_news(a),
            Event::AppleKept(yes) => self.held(1, |a| a.apple.kept = yes),
            Event::AppleForgot(r) => self.apple_forgot(r),
            Event::Account(s, a) => {
                match &a {
                    Account::Failed(e) => self.warn(format!("{}: {e}", s.name())),
                    Account::In(_) if matches!(self.accounts[slot(s)], Account::Busy) => {
                        self.say(format!("Signed in to {}.", s.name()));
                        self.cmds.push(Cmd::Save);
                    }
                    _ => {}
                }
                let was = matches!(self.accounts[slot(s)], Account::In(_));
                self.accounts[slot(s)] = a;
                // Another account, another home page.
                if was != matches!(self.accounts[slot(s)], Account::In(_)) && s != Service::Local {
                    self.homes[slot(s)] = None;
                    self.homing[slot(s)] = false;
                    if s == Service::YouTube {
                        self.tube_account();
                    }
                    if matches!(self.mode, Mode::Page(p) if p.service() == Some(s)) && !self.tube_open() {
                        self.ask_front(s);
                    }
                }
                (0..3).for_each(|p| self.fix(p));
            }
            Event::Cover(t, id) => {
                if self.now() == Some(&t) && id != self.cover.0 {
                    self.cover = (id, self.cover.0, self.t);
                }
            }
            // Progress of work that was stopped meanwhile.
            Event::Work(Some(_)) if self.work.is_none() => {}
            Event::Work(w) => self.held(1, |a| a.work = w),
            Event::NewList(name, tracks, missing) => {
                self.work = None;
                self.make(&name, &tracks, missing);
            }
            Event::Brought(b) => self.brought(b),
            Event::Repaired(n, b) => self.broken_news(n, b),
            Event::Best(t, r) => self.best_news(t, r),
            Event::LinkEnded(s) => {
                self.linked[slot(s)] = false;
                self.fix(1);
            }
            Event::Linked(s, r) => match r {
                Ok(()) => {
                    self.linked[slot(s)] = true;
                    self.say(format!("{} is linked. Press O on a playlist to save it there.", s.name()));
                }
                Err(e) => self.warn(e),
            },
            Event::Say(m, bad) => {
                if bad { self.warn(m) } else { self.say(m) }
            }
            Event::Together(n, e) => self.held(1, |a| a.together_news(n, e)),
            Event::Tones(t, c) => self.tint_news(&t, c),
            Event::Follow(n) => self.follow_news_in(n),
            e => self.page_news(e),
        }
    }

    // ---- time and motion ----

    pub fn ease(&self, from: f64, ms: f64) -> f32 {
        if self.set.effects == "off" {
            return 1.0;
        }
        let k = ((self.t - from) / ms).clamp(0.0, 1.0);
        (1.0 - (1.0 - k).powi(3)) as f32
    }
    fn vol_goal(&self) -> f32 {
        if self.muted { 0.0 } else { self.set.volume as f32 }
    }
    pub fn loud(&self) -> f32 {
        self.band.iter().chain(&self.peak).chain(&self.vu).fold(0.0, |m, v| m.max(*v))
    }

    fn moving(&self) -> bool {
        let soon = |from: f64, ms: f64| self.t - from < ms;
        self.fade.is_some_and(|f| soon(f.1, 400.0))
            || self.tinting()
            || soon(self.changed, 700.0)
            || self.flash.is_some_and(|f| soon(f.1, 900.0))
            || soon(self.view, 120.0)
            || self.trails.iter().any(|r| soon(r.2, 280.0))
            || soon(self.line_at, 300.0)
            || soon(self.vis_at, 350.0)
            || soon(self.cover.2, 500.0)
            || self.vol != self.vol_goal()
            || self.eq_shown != self.set.equalizer.gain
            || (0..3).any(|p| (self.glide[p] - self.off[p] as f32).abs() > 0.4)
            || (!self.msg.is_empty() && (soon(self.msg_at, 250.0) || (!self.bad && !soon(self.msg_at, NOTE_MS - 350.0))))
            || (self.at - self.shown).abs() > 0.4
            || self.focus_fades()
    }

    /// Frames a second this moment needs. 0 means the clock is enough.
    pub fn rate(&self) -> u32 {
        if self.small() {
            return 0;
        }
        if self.testing() {
            return 30;
        }
        if self.set.effects == "off" {
            return if self.waiting() { 4 } else { 0 };
        }
        if self.moving() {
            return 30;
        }
        if self.mode == Mode::Surround && self.sounding() && self.set.surround.kind != Kind::Off {
            return 30;
        }
        if self.stage_seen() && (self.sounding() || self.loud() > 0.0) {
            return 30;
        }
        // The progress line moves one dot at a time.
        let secs = self.now().map_or(0, |t| t.secs).max(1);
        let line = if self.sounding() { ((self.w * self.dots) as u32).div_ceil(secs).clamp(1, 30) * if self.practice.speed > 100 { 2 } else { 1 } } else { 0 };
        let line = if self.breathing() { line.max(15) } else { line };
        if self.pending.is_some() || self.waiting() || self.smart_busy() { line.max(12) } else { line }
    }

    pub fn sounding(&self) -> bool {
        self.loaded && !self.paused && !self.ended
    }

    /// Bars rise fast and fall with gravity, peaks hang before they drop, needles swing with weight.
    fn physics(&mut self, ms: f32, want: &[f32; BANDS]) {
        let k = ms / 1000.0;
        let (up, fall) = (1.0 - (-ms / 30.0).exp(), 1.0 - (-ms / 170.0).exp());
        let sounding = self.sounding();
        if sounding {
            self.hits.retain(|h| self.vt - h.1 < 6000.0);
        } else {
            // The picture of the last seconds fades.
            self.past.iter_mut().flatten().for_each(|v| *v *= 1.0 - k * 4.0);
        }
        for i in 0..BANDS {
            let (b, want) = (self.band[i], if sounding { want[i] } else { 0.0 });
            self.band[i] = b + (want - b) * if want > b { up } else { fall };
            if self.band[i] >= self.peak[i] {
                (self.peak[i], self.hold[i]) = (self.band[i], 0.0);
            } else {
                self.hold[i] += ms;
                if self.hold[i] > 260.0 {
                    self.peak[i] = self.band[i].max(self.peak[i] - (self.hold[i] - 260.0) * 0.003 * k);
                }
            }
        }
        for c in 0..2 {
            let goal = self.parts.needles()[c];
            self.swing[c] += ((goal - self.vu[c]) * 190.0 - self.swing[c] * 21.0) * k;
            self.vu[c] = (self.vu[c] + self.swing[c] * k).max(0.0);
        }
        if !self.sounding() && self.loud() < 0.015 {
            (self.band, self.peak, self.vu, self.swing) = ([0.0; BANDS], [0.0; BANDS], [0.0; 2], [0.0; 2]);
            self.parts = Parts::default();
            self.hits.clear();
            self.past.clear();
        }
    }

    /// What the drums and the voice did since the last frame.
    pub fn beat(&mut self, parts: Parts, hit: [bool; 3], ms: f64) {
        self.parts = parts;
        self.parts.light = self.glow.step(parts.level, (ms.min(200.0) * self.tempo()) as f32, !self.sounding());
        self.tint_time(parts, ms);
        for (i, _) in hit.iter().enumerate().filter(|h| *h.1) {
            // Drawings take a random place from this moment, in steps of 40 ms. Between two steps they would jump.
            self.hits.push_front((i as u8, (self.vt / 40.0).floor() * 40.0, [parts.kick, parts.snare, parts.hat][i]));
        }
        self.hits.truncate(48);
        if self.sounding() {
            self.travel += ms.min(200.0) * self.tempo() * parts.speed() as f64;
        }
    }

    /// Calm effects move slower, but just as smoothly.
    fn tempo(&self) -> f64 {
        if self.set.effects == "calm" { 0.5 } else { 1.0 }
    }

    /// Time passes. `want` is how loud each band is now.
    pub fn advance(&mut self, ms: f64, want: &[f32; BANDS]) {
        self.t += ms;
        self.hear_tick(ms);
        let (still, seen) = (self.set.effects == "off", self.stage_seen());
        let (part, tempo) = (ms.min(400.0), self.tempo());
        if !still && seen {
            let mut left = part;
            while left > 0.0 {
                let d = left.min(8.0);
                left -= 8.0;
                // After a pause time runs on until the picture has come to rest, so what was hit before it still runs out.
                if self.sounding() || self.loud() > 0.0 {
                    self.vt += d * tempo;
                }
                self.physics((d * tempo) as f32, want);
                if self.vt - self.past_at >= 60.0 {
                    self.past_at = self.vt;
                    self.past.push_front(self.band);
                    self.past.truncate(80);
                }
            }
        } else if self.sounding() {
            self.vt += part * tempo;
        }
        if seen && self.set.visualizer_turns == "time" && self.sounding() && self.t - self.vis_at >= 30_000.0 {
            self.turn_vis();
        }
        if self.fade.is_some_and(|f| self.t - f.1 >= 400.0) {
            self.fade = None;
        }
        let near = |a: f32, b: f32, close: f32, slow: f64| if still || (b - a).abs() < close { b } else { a + (b - a) * (1.0 - (-ms / slow).exp()) as f32 };
        for p in 0..3 {
            let to = self.off[p] as f32;
            self.glide[p] = if (to - self.glide[p]).abs() > 400.0 { to } else { near(self.glide[p], to, 0.3, 75.0) };
        }
        for b in 0..10 {
            self.eq_shown[b] = near(self.eq_shown[b], self.set.equalizer.gain[b], 0.15, 80.0);
        }
        self.vol = near(self.vol, self.vol_goal(), 0.6, 80.0);
        if self.sounding() {
            self.shown += ms / 1000.0 * self.pace();
        }
        self.along(ms);
        self.pod_tick();
        let d = self.at - self.shown;
        self.shown = if still || d.abs() < 0.05 { self.at } else { self.shown + d * (1.0 - (-ms / 70.0).exp()) };
        if !self.msg.is_empty() && !self.bad && self.t - self.msg_at >= NOTE_MS {
            self.hush();
        }
        if let Some(Sleep::At(a)) = self.sleep {
            if self.t >= a {
                self.sleep = None;
                self.ears_touched();
                if self.more || self.sounding() || self.means_to_play() || self.room_plays() {
                    self.set_playing(false);
                    self.say("The sleep timer stopped the music.");
                }
                self.sleep_won();
            }
        }
        self.focus_tick();
        self.follow_tick();
        self.offline_step();
        self.smart_tick();
        self.buds_tick();
        if let Some(a) = self.asked {
            let (text, link) = (self.text.trim().to_string(), self.is_link());
            let ask = !text.is_empty() && (!link || self.link_song().is_some());
            if self.t - a >= HINT_WAIT && !self.hinted {
                self.hinted = true;
                if ask && !link {
                    self.cmds.push(Cmd::Hint(self.seq, text.clone()));
                }
            }
            if self.t - a >= SEARCH_WAIT {
                self.asked = None;
                if ask {
                    self.cmds.push(Cmd::Search(self.seq, text));
                }
            }
        }
        self.get_ready();
    }

    /// The YouTube song under the cursor: most likely the one that is played next.
    fn under_cursor(&self) -> Option<Track> {
        if self.wide || matches!(self.typing, Typing::Line(_)) || !matches!(self.mode, Mode::List | Mode::Search | Mode::Page(_)) {
            return None;
        }
        let (t, _) = self.song()?;
        // A file needs no time to open, and one that is only online would be fetched by merely scrolling past.
        (!matches!(t.service, Service::Local | Service::Podcast) && (t.service == Service::YouTube || !self.spotify_in()) && self.now() != Some(&t) && !self.failed.contains(&t.id)).then_some(t)
    }

    fn rest_wait(&self) -> f64 {
        REST[(self.mode != Mode::Search) as usize]
    }

    /// Look a song's audio up before it is wanted: the one the cursor rests on, and the next one in good time.
    fn get_ready(&mut self) {
        let here = self.under_cursor();
        if self.rest.as_ref().map(|r| &r.0) != here.as_ref() {
            self.rest = here.map(|t| (t, self.t));
        }
        if self.pending.is_some() {
            return;
        }
        let near_end = self.sounding() && self.now().is_some_and(|t| (t.secs as f64 - self.at) / self.pace() < 30.0);
        let want = match &self.rest {
            Some((t, since)) if !near_end => {
                if self.t - since < self.rest_wait() {
                    return;
                }
                Some(t.clone())
            }
            _ if self.loaded => self.next_up().map(|p| p.track),
            _ => return,
        };
        if self.prep.as_ref().map(|p| &p.0) != want.as_ref() {
            self.prep = want.clone().map(|t| (t, Ready::Working));
            if let Some(t) = want {
                self.cmds.push(Cmd::Prepare(t));
            }
        }
    }

    /// Milliseconds until something is due although nothing moves.
    pub fn due(&self) -> f64 {
        let note = if self.msg.is_empty() || self.bad { 1000.0 } else { self.msg_at + NOTE_MS - 350.0 - self.t };
        let ask = self.asked.map_or(1000.0, |a| a + if self.hinted { SEARCH_WAIT } else { HINT_WAIT } - self.t);
        let rest = self.rest.as_ref().map_or(1000.0, |r| r.1 + self.rest_wait() - self.t);
        let line = match &self.lyrics {
            Some(Lyrics::Timed(v)) if self.sounding() => v.iter().find(|l| l.at as f64 > self.at).map_or(1000.0, |l| (l.at as f64 - self.at) * 1000.0 / self.pace() + 5.0),
            _ => 1000.0,
        };
        note.min(self.mix_due()).min(self.room_due()).min(self.focus_due()).min(ask).min(line).min(if rest > 0.0 { rest } else { 1000.0 }).clamp(10.0, 1000.0)
    }

    pub fn colours(&self) -> super::theme::Theme {
        match self.fade {
            Some((from, t)) => self.look(from).between(&self.look(self.theme), self.ease(t, 400.0)),
            None => self.look(self.theme),
        }
    }

    pub fn resize(&mut self, w: usize, h: usize) {
        if (w, h) != (self.w, self.h) {
            self.held(0, |a| (a.w, a.h) = (w, h));
            if !self.small() {
                (0..3).for_each(|p| self.fix(p));
                (0..3).for_each(|p| self.glide[p] = self.off[p] as f32);
            }
        }
    }
}

const HELP_A: &[(&str, &str)] = &[
    ("FIND", ""),
    ("/  ctrl+E", "search everything"),
    ("ctrl+V", "paste a link, or many Spotify songs"),
    ("enter", "play the selected song"),
    ("w", "go to the playing song"),
    ("1  2  3", "queue, browse, lyrics"),
    ("[  ]  H", "page before, next page, Home"),
    ("R", "refresh this page"),
    ("left, right", "music or all of YouTube, at the top of its page"),
    ("W", "describe what you want to hear"),
    ("{  }", "fold the left or right side"),
    ("tab, arrows", "move between panes and rows"),
    ("page up, down", "move a page"),
    ("g  G", "first row, last row"),
    ("", ""),
    ("PLAY", ""),
    ("space", "pause or play"),
    ("n  p", "next, previous"),
    (",  .", "back or forward 10 seconds"),
    ("", "in an episode 15 back, 30 forward"),
    ("-  =  m", "volume (up to 200%), mute"),
    ("E  S", "equalizer, surround sound"),
    ("y", "karaoke: turn the singer down"),
    ("T", "stop after this song, or a sleep timer"),
    ("X", "repeat a part: start, end, off"),
    ("Y", "speed and pitch"),
    ("s  r", "shuffle, repeat"),
    ("in E", "hearing profile, for each ear"),
    ("U  F", "headphones, their next noise control"),
    ("N", "focus: work and breaks in turns"),
];
const HELP_B: &[(&str, &str)] = &[
    ("QUEUE", ""),
    ("a  A", "add to the end, play next"),
    ("x", "remove; an episode: finished, or not"),
    ("J  K", "move down, move up, or drag"),
    ("c", "clear the songs you added"),
    ("u", "undo, step by step"),
    ("f", "keep in Saved songs, or let go"),
    ("", ""),
    ("PLAYLISTS", ""),
    ("P", "play a playlist from the start"),
    ("o", "put the song into a playlist, follow its artist"),
    ("O", "copy, export, repair, delete"),
    ("B", "the best version of a song"),
    ("M", "a mix from a YouTube song"),
    ("d", "save the song to this PC"),
    ("", ""),
    ("LOOK", ""),
    ("v", "choose a visualizer"),
    ("V  b", "next or previous visualizer"),
    ("z", "visualizer on the full screen"),
    ("e", "effects: full, calm, off"),
    ("t  D", "themes, roomy or compact rows"),
    ("L", "lyrics in the middle"),
    ("", ""),
    ("OTHER", ""),
    ("i", "accounts and memory"),
    ("C", "listen together with others"),
    ("esc", "close, or cancel a starting song"),
    ("q", "quit"),
    ("mouse", "click, double-click, wheel, drag"),
];
