use craft_anything_formats::fsread::{Limits, jffs2};

fn dirent_le(pino: u32, version: u32, ino: u32, name: &[u8], dtype: u8) -> Vec<u8> {
    let nsize = name.len();
    let body_len = 28 + nsize;
    let totlen = (12 + body_len + 3) & !3;
    let mut node = vec![0u8; totlen];
    node[0..2].copy_from_slice(&0x1985u16.to_le_bytes());
    node[2..4].copy_from_slice(&0xe001u16.to_le_bytes());
    node[4..8].copy_from_slice(&(totlen as u32).to_le_bytes());
    node[12..16].copy_from_slice(&pino.to_le_bytes());
    node[16..20].copy_from_slice(&version.to_le_bytes());
    node[20..24].copy_from_slice(&ino.to_le_bytes());
    node[28] = nsize as u8;
    node[29] = dtype;
    node[40..40 + nsize].copy_from_slice(name);
    node
}

fn inode_le(ino: u32, version: u32, isize: u32, offset: u32, compr: u8, data: &[u8]) -> Vec<u8> {
    let csize = data.len();
    let dsize = data.len();
    let body_len = 68 + csize;
    let totlen = (12 + body_len + 3) & !3;
    let mut node = vec![0u8; totlen];
    node[0..2].copy_from_slice(&0x1985u16.to_le_bytes());
    node[2..4].copy_from_slice(&0xe002u16.to_le_bytes());
    node[4..8].copy_from_slice(&(totlen as u32).to_le_bytes());
    node[12..16].copy_from_slice(&ino.to_le_bytes());
    node[16..20].copy_from_slice(&version.to_le_bytes());
    node[28..32].copy_from_slice(&isize.to_le_bytes());
    node[44..48].copy_from_slice(&offset.to_le_bytes());
    node[48..52].copy_from_slice(&(csize as u32).to_le_bytes());
    node[52..56].copy_from_slice(&(dsize as u32).to_le_bytes());
    node[56] = compr;
    node[68..68 + csize].copy_from_slice(data);
    node
}

#[test]
fn garbage_between_node_groups_does_not_stop_the_scan() {
    let first_dir = dirent_le(1, 1, 2, b"first", 8);
    let first_ino = inode_le(2, 2, 5, 0, 0, b"FIRST");
    let second_dir = dirent_le(1, 2, 3, b"second", 8);
    let second_ino = inode_le(3, 2, 6, 0, 0, b"SECOND");
    let mut img = first_dir;
    img.extend_from_slice(&first_ino);
    img.extend_from_slice(&[0x12, 0x34, 0x56, 0x78]);
    img.extend_from_slice(&second_dir);
    img.extend_from_slice(&second_ino);

    let read = jffs2::read(&img, &Limits::default());
    assert!(read.entries.iter().any(|e| e.path == "first"));
    assert!(read.entries.iter().any(|e| e.path == "second"));
    assert!(!read.complete, "damaged block must flag incomplete");
}
