use anathema_xboot::boot_data::memory_map_copy_len;

#[test]
fn memory_map_copy_len_ignores_buffer_slack() {
    // uefi-rs backing buffers are larger than the map; the slack holds stale or zeroed descriptors
    assert_eq!(memory_map_copy_len(48 * 130, 48 * 118, 48, 0x10000), 48 * 118);
    // capped to whole descriptors
    assert_eq!(memory_map_copy_len(48 * 2000, 48 * 1500, 48, 0x10000), 0x10000 / 48 * 48);
    assert_eq!(memory_map_copy_len(100, 200, 48, 0x10000), 96);
    assert_eq!(memory_map_copy_len(100, 200, 0, 0x10000), 0);
}
