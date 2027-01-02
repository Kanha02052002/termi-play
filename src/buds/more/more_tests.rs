use super::*;
use std::time::Duration;

#[test]
fn at_most_once_a_second() {
    let (mut s, start) = (Seldom::default(), Instant::now());
    let yes = |s: &mut Seldom, ms| s.at(start + Duration::from_millis(ms));
    assert!(yes(&mut s, 0) && !yes(&mut s, 1) && !yes(&mut s, 999) && yes(&mut s, 1000) && !yes(&mut s, 1500));
}
