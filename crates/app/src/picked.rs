use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Nothing,
    Cancelled,
    File { fd: i32, name: String },
}

pub fn parse_answer(text: &str) -> Answer {
    match text.trim_end() {
        "" => Answer::Nothing,
        "cancel" => Answer::Cancelled,
        other => match other.split_once('\t') {
            Some((fd, name)) => match fd.parse() {
                Ok(fd) => Answer::File {
                    fd,
                    name: name.to_string(),
                },
                Err(_) => Answer::Cancelled,
            },
            None => Answer::Cancelled,
        },
    }
}

pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim_matches('.').trim().to_string();
    if cleaned.is_empty() {
        "picked-file".to_string()
    } else {
        cleaned
    }
}

pub fn import_picked(mut src: impl Read, name: &str, dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let target = dir.join(safe_name(name));
    let tmp = target.with_extension("part");
    let copied = fs::File::create(&tmp).and_then(|mut out| io::copy(&mut src, &mut out));
    if let Err(e) = copied {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, &target)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn temp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("vehiclebench-picked-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_picked_document_is_copied_into_the_app_folder() {
        let dir = temp("copy");
        let path = import_picked(Cursor::new(b"ATZ\r>".to_vec()), "trip one.log", &dir).unwrap();
        assert_eq!(path, dir.join("trip one.log"));
        assert_eq!(fs::read(&path).unwrap(), b"ATZ\r>");
        let again = import_picked(Cursor::new(b"new".to_vec()), "trip one.log", &dir).unwrap();
        assert_eq!(fs::read(again).unwrap(), b"new");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_hostile_display_name_stays_inside_the_folder() {
        let dir = temp("name");
        let path = import_picked(Cursor::new(vec![1]), "../../etc/evil.toml", &dir).unwrap();
        assert_eq!(path, dir.join("evil.toml"));
        assert_eq!(safe_name(""), "picked-file");
        assert_eq!(safe_name(".."), "picked-file");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_failed_read_leaves_no_half_file() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("gone"))
            }
        }
        let dir = temp("broken");
        assert!(import_picked(Broken, "a.log", &dir).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_picker_answer_is_read() {
        assert_eq!(parse_answer(""), Answer::Nothing);
        assert_eq!(parse_answer("cancel"), Answer::Cancelled);
        assert_eq!(
            parse_answer("57\ttrip.log"),
            Answer::File {
                fd: 57,
                name: "trip.log".into()
            }
        );
        assert_eq!(parse_answer("x\ttrip.log"), Answer::Cancelled);
    }
}
