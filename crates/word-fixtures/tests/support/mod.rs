use std::io::Read;

pub fn generated_copy(variable: &str, max_package_size: u64) -> Vec<u8> {
    let path = std::env::var_os(variable)
        .unwrap_or_else(|| panic!("set {variable} to the generated Save As output"));
    let metadata = std::fs::metadata(&path).expect("read document metadata");
    assert!(metadata.is_file(), "the generated copy must be a file");
    assert!(
        metadata.len() <= max_package_size,
        "copy exceeds package limit"
    );
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .expect("open the generated copy")
        .take(max_package_size + 1)
        .read_to_end(&mut bytes)
        .expect("read the generated copy");
    assert!(
        bytes.len() as u64 <= max_package_size,
        "copy exceeds package limit"
    );
    bytes
}
