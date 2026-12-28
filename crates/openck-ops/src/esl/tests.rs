use super::*;

#[test]
fn ranges_by_hedr() {
    assert_eq!(light_range(true).count(), 4095);
    assert_eq!(light_range(false).count(), 2048);
    assert!(!light_range(false).contains(&0x7FF));
}
