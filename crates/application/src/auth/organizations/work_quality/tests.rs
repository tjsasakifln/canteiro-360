use super::*;

#[test]
fn supplier_jpeg_download_strips_metadata_from_exact_original() {
    let mut jpeg = b"\xff\xd8\xff\xe1\x00\x08Exif\0\0\xff\xfe\x00\x06TEST".to_vec();
    jpeg.extend_from_slice(b"\xff\xc0\x00\x0b\x08\x00\x01\x00\x01\x01\x01\x11\x00\xff\xda\x00\x08\x01\x01\x00\x00\x3f\x00\x7f\xff\xd9");
    let hash = format!("{:x}", Sha256::digest(&jpeg));
    let (internal, internal_hash) =
        attachment_copy(jpeg.clone(), hash.clone(), "image/jpeg", true).unwrap();
    assert_eq!(internal, jpeg);
    assert_eq!(internal_hash, hash);
    let (supplier, supplied_hash) =
        attachment_copy(jpeg.clone(), hash.clone(), "image/jpeg", false).unwrap();
    assert!(!supplier.windows(4).any(|b| b == b"Exif" || b == b"TEST"));
    assert_ne!(hash, supplied_hash);
    assert_eq!(supplied_hash, format!("{:x}", Sha256::digest(&supplier)));
    canteiro_domain::work_diary::jpeg::validate(&supplier).unwrap();
    assert!(attachment_copy(vec![255, 216, 0], String::new(), "image/jpeg", false).is_err());
}
