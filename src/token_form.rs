// Read by build.rs and by apple.rs, so that both ask the same.

/// Whether this looks like a developer token for Apple Music: three parts of letters, digits, "-" and "_" with dots between them.
/// A private key never does, so one that was set by mistake stops the build before it gets into the program.
pub const fn token_form(t: &str) -> bool {
    let b = t.as_bytes();
    if b.len() > 2000 {
        return false;
    }
    let (mut i, mut dots, mut part) = (0, 0, 0);
    while i < b.len() {
        match b[i] {
            b'.' if part == 0 => return false,
            b'.' => (dots, part) = (dots + 1, 0),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => part += 1,
            _ => return false,
        }
        i += 1;
    }
    dots == 2 && part > 0
}
