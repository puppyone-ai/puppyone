use super::*;

#[test]
fn extended_path_applies_verbatim_prefixes_for_drive_and_unc_paths() {
    assert_eq!(
        extended_path(Path::new(r"C:\Users\dev\docs\file.txt")),
        PathBuf::from(r"\\?\C:\Users\dev\docs\file.txt")
    );
    assert_eq!(
        extended_path(Path::new("C:/Users/dev/docs/file.txt")),
        PathBuf::from(r"\\?\C:\Users\dev\docs\file.txt")
    );
    assert_eq!(
        extended_path(Path::new(r"\\fileserver\share\dir\file.txt")),
        PathBuf::from(r"\\?\UNC\fileserver\share\dir\file.txt")
    );
    assert_eq!(
        extended_path(Path::new(r"\\?\C:\already\verbatim.txt")),
        PathBuf::from(r"\\?\C:\already\verbatim.txt")
    );
}
