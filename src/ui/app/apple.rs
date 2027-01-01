//! Apple Music on the screen: its group on the left, its part of the accounts page, and where its songs really come from.
//! Signing in is UNTESTED, and only there when this build has a developer token.
use super::*;

/// The number of its group on the left, after the lists made here, Spotify's and YouTube's.
pub const GROUP: usize = 3;

pub struct Apple {
    /// This build can sign in.
    pub can: bool,
    pub account: Account,
    /// A login lies on this PC, perhaps from a build that can sign in.
    pub kept: bool,
    /// The song that plays, and where its sound comes from. Only the engine knows.
    pub from: Option<(Arc<str>, Service)>,
}

impl Default for Apple {
    fn default() -> Self {
        Apple { can: false, account: Account::Out, kept: false, from: None }
    }
}

/// The service a list belongs to.
pub fn service_of(id: &ListId) -> Service {
    match id {
        ListId::YouTube(_) => Service::YouTube,
        ListId::Apple(_) => Service::Apple,
        _ => Service::Spotify,
    }
}

/// A list that was kept by its address.
pub fn kept_id(id: &str) -> ListId {
    if id.starts_with("apple:") { ListId::Apple(id.into()) } else if id.starts_with("spotify:") { ListId::Spotify(id.into()) } else { ListId::YouTube(id.into()) }
}

impl App {
    fn has_apple(&self) -> bool {
        self.group(GROUP).next().is_some()
    }

    /// Whether this group of playlists is folded in.
    pub fn is_closed(&self, g: usize) -> bool {
        self.set.closed.get(g).copied().unwrap_or(self.set.closed_apple)
    }

    pub(super) fn turn_group(&mut self, g: usize) {
        let c = self.set.closed.get_mut(g).unwrap_or(&mut self.set.closed_apple);
        *c = !*c;
    }

    /// Its group on the left. Without lists and without a way to sign in there is none.
    pub(super) fn apple_tree(&self) -> Vec<Row<'_>> {
        if !self.apple.can && !self.has_apple() {
            return Vec::new();
        }
        let mut o = vec![Row::Fold(GROUP)];
        if !self.is_closed(GROUP) {
            o.extend(self.group(GROUP).map(Row::Shelf));
            match self.apple.account {
                _ if !self.apple.can => {}
                Account::In(_) => {}
                Account::Busy => o.push(Row::Note("  Signing in...".into())),
                _ => o.push(Row::Do(Job::SignIn(GROUP), "Sign in (untested)".into(), None)),
            }
        }
        o
    }

    /// Its part of the Playlists page.
    pub(super) fn apple_lists(&self) -> Vec<Row<'_>> {
        if !self.has_apple() {
            return Vec::new();
        }
        let mut o = vec![Row::Service(Service::Apple, "APPLE MUSIC".into())];
        o.extend(self.group(GROUP).map(Row::Shelf));
        o.push(Row::Blank);
        o
    }

    /// Its part of the accounts page.
    pub(super) fn apple_account(&self) -> Vec<Row<'_>> {
        let state = match &self.apple.account {
            _ if !self.apple.can => "links and library files",
            Account::Out => "signed out",
            Account::Busy => "signing in...",
            Account::In(_) => "signed in",
            Account::Failed(_) => "not signed in",
        };
        let mut o = vec![Row::Account(None, "Apple Music".into(), state.into()), Row::Note("Public songs, albums and playlists open from a pasted link, and a library from the file that iTunes or the Music app on a Mac makes (File, Library, Export Library): the songs play from YouTube, or from Spotify with Premium, because Apple's own sound only plays in Apple's players.".into())];
        let forget = Row::Do(Job::AppleOut, "Forget the Apple Music login".into(), None);
        if !self.apple.can {
            if self.apple.kept {
                o.extend([forget, Row::Note("A login from before is still on this PC. This TermiPlay doesn't use it.".into())]);
            }
            return o;
        }
        if let Account::Failed(e) = &self.apple.account {
            o.push(Row::Warn(e.clone()));
        }
        if !matches!(self.apple.account, Account::In(_)) {
            o.push(Row::Do(Job::AppleIn, "Sign in to Apple Music (untested)".into(), None));
        }
        if self.apple.kept {
            o.push(forget);
        }
        o.push(Row::Note(if matches!(self.apple.account, Account::Busy) { "Finish in the browser page that opened. If Apple's window stays empty, another browser may help." } else { "Signing in adds your own playlists and loved songs, to read only. It hasn't been tried with a real account yet." }.into()));
        o
    }

    pub(super) fn apple_job(&mut self, sign_in: bool) {
        if sign_in {
            self.apple.account = Account::Busy;
            self.cmds.push(Cmd::SignIn(Service::Apple, None));
            self.say("Your browser is opening. Sign in to Apple Music there, then come back. This is untested.");
        } else {
            self.apple.account = Account::Out;
            self.shelve(Service::Apple, Vec::new());
            self.cmds.push(Cmd::SignOut(Service::Apple));
            self.say("Forgetting the Apple Music login...");
        }
    }

    /// Whether the login is gone now.
    pub(super) fn apple_forgot(&mut self, r: Result<(), String>) {
        self.held(1, |s| s.apple.kept = r.is_err());
        match r {
            Ok(()) => self.say("TermiPlay forgot the Apple Music login."),
            Err(e) => self.warn(e),
        }
    }

    pub(super) fn apple_news(&mut self, a: Account) {
        match &a {
            Account::Failed(e) => self.warn(format!("Apple Music: {e}")),
            Account::In(_) if matches!(self.apple.account, Account::Busy) => self.say("Signed in to Apple Music."),
            _ => {}
        }
        self.held(0, |s| s.held(1, |s| s.apple.account = a));
    }

    /// Where the sound of the playing song comes from. For one of Apple Music's songs that is only known once it plays.
    pub fn heard_from(&self, t: &Track) -> Option<Service> {
        match t.service {
            Service::Apple => self.apple.from.as_ref().filter(|f| f.0 == t.id).map(|f| f.1),
            _ if self.borrowed => Some(Service::YouTube),
            s => Some(s),
        }
    }

    /// The link in the search box, if it is one to Apple Music.
    pub(super) fn apple_link(&self) -> Option<crate::apple::Link> {
        crate::apple::asked(&self.text)?.ok()
    }
}
