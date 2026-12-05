use craft_anything_formats::fsread::{Limits, squashfs};
use craft_anything_testkit::firmware::{SQUASHFS_README, squashfs_image};

#[test]
fn a_file_skipped_by_its_size_budget_keeps_its_declared_size() {
    let data = squashfs_image();
    for limits in [Limits { max_file_bytes: 0, ..Limits::default() }, Limits { max_total_bytes: 0, ..Limits::default() }] {
        let image = squashfs::read(&data, &limits);
        let file = image.entries.iter().find(|e| e.path == "readme").unwrap();
        assert_eq!(file.size, SQUASHFS_README.len() as u64);
        assert!(file.data.is_none());
        assert!(!image.complete);
    }
    let image = squashfs::read(&data, &Limits::default());
    let file = image.entries.iter().find(|e| e.path == "readme").unwrap();
    assert_eq!(file.size, SQUASHFS_README.len() as u64);
    assert_eq!(file.data.as_deref(), Some(SQUASHFS_README));
}
