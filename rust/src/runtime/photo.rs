use crate::platform::Canvas;
use std::path::{Path, PathBuf};
pub fn import(source: &Path, data: &Path) -> Result<PathBuf, String> {
    let photo = Canvas::load_photo(source)?;
    let folder = data.join("astra-photos");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let guid = unsafe { windows::Win32::System::Com::CoCreateGuid() }.map_err(|e| e.to_string())?;
    let name = format!(
        "photo-{}.png",
        format!("{guid:?}").replace('-', "").to_lowercase()
    );
    let path = folder.join(name);
    photo.save_png(&path)?;
    Ok(path)
}
/// Only remove our generated copy, after the new document has been saved.
pub fn retire(previous: &str, data: &Path) {
    let path = Path::new(previous);
    let folder = data.join("astra-photos");
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let managed = name.starts_with("photo-")
        && name.ends_with(".png")
        && name.len() == 42
        && name[6..38].chars().all(|c| c.is_ascii_hexdigit());
    if managed && path.parent() == Some(folder.as_path()) {
        let _ = std::fs::remove_file(path);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_photo_import_is_opaque_bounded_and_does_not_delete_original() {
        let data =
            std::env::temp_dir().join(format!("interesting-rust-photo-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let path = data.join("source.png");
        let mut c = Canvas::new(4000, 2).unwrap();
        c.clear(0x80ff0000);
        c.save_png(&path).unwrap();
        let imported = import(&path, &data).unwrap();
        let out = Canvas::load(&imported).unwrap();
        assert_eq!((out.width, out.height), (3840, 2));
        assert!(out.pixels.chunks_exact(4).all(|p| p[3] == 255));
        retire(path.to_str().unwrap(), &data);
        assert!(path.is_file());
        retire(imported.to_str().unwrap(), &data);
        assert!(!imported.exists());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(data.join("astra-photos")).unwrap();
        std::fs::remove_dir(data).unwrap();
    }
}
