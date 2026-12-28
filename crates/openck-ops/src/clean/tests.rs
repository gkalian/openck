use super::*;

#[test]
fn constants() {
    assert_eq!(UDR_Z.to_le_bytes(), (-30000.0f32).to_le_bytes());
    assert_eq!(PLAYER_REF, 0x14);
}
