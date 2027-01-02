use super::Talk;

/// None when they are not of this brand, or a model that is not known well enough.
pub fn find(_name: &str, _services: &[u128]) -> Option<Box<dyn Talk>> {
    None
}
