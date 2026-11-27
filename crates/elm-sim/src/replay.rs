use std::path::Path;

use link::{Link, LinkError};

use crate::server::IDLE_POLL;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayEntry {
    pub command: String,
    pub answer: Vec<String>,
    pub prompt: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Replay {
    pub name: String,
    pub entries: Vec<ReplayEntry>,
    pos: usize,
    pub misses: Vec<String>,
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_uppercase)
        .collect()
}

impl Replay {
    pub fn parse(name: &str, text: &str) -> Result<Self, String> {
        let mut entries: Vec<ReplayEntry> = Vec::new();
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim_end();
            if line.trim().is_empty() || line.starts_with('#') {
                if line.starts_with("# no prompt")
                    && let Some(last) = entries.last_mut()
                {
                    last.prompt = false;
                }
                continue;
            }
            if let Some(cmd) = line.strip_prefix('>') {
                entries.push(ReplayEntry {
                    command: cmd.trim().to_string(),
                    answer: Vec::new(),
                    prompt: true,
                });
            } else if let Some(ans) = line.strip_prefix('<') {
                let Some(last) = entries.last_mut() else {
                    return Err(format!(
                        "{name} line {}: an answer before any command",
                        n + 1
                    ));
                };
                last.answer.push(ans.trim().to_string());
            } else {
                return Err(format!(
                    "{name} line {}: {line:?} starts with neither > nor <",
                    n + 1
                ));
            }
        }
        if entries.is_empty() {
            return Err(format!("{name} holds no commands"));
        }
        Ok(Replay {
            name: name.to_string(),
            entries,
            pos: 0,
            misses: Vec::new(),
        })
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("could not read {}: {e}", path.display()))?;
        Self::parse(&path.display().to_string(), &text)
    }

    pub fn answer(&mut self, command: &str) -> Option<ReplayEntry> {
        let want = norm(command);
        let found = (self.pos..self.entries.len())
            .chain(0..self.pos)
            .find(|&i| norm(&self.entries[i].command) == want);
        match found {
            Some(i) => {
                self.pos = i + 1;
                Some(self.entries[i].clone())
            }
            None => {
                self.misses.push(command.to_string());
                None
            }
        }
    }

    pub fn played_all(&self) -> bool {
        self.pos >= self.entries.len()
    }
}

pub fn serve_replay<L: Link>(mut link: L, mut replay: Replay) -> Replay {
    let mut carry: Vec<u8> = Vec::new();
    loop {
        link.set_timeout(IDLE_POLL);
        let line = match link.read_until(b'\r') {
            Ok(mut l) => {
                carry.append(&mut l);
                std::mem::take(&mut carry)
            }
            Err(LinkError::Timeout { mut partial, .. }) => {
                carry.append(&mut partial);
                continue;
            }
            Err(_) => return replay,
        };
        let text: String = String::from_utf8_lossy(&line)
            .chars()
            .filter(|c| *c != '\n')
            .collect();
        let out = match replay.answer(text.trim()) {
            Some(entry) => {
                let mut s = String::new();
                for a in &entry.answer {
                    s.push_str(a);
                    s.push('\r');
                }
                s.push('\r');
                if entry.prompt {
                    s.push('>');
                }
                s
            }
            None => "?\r\r>".to_string(),
        };
        if link.send(out.as_bytes()).is_err() {
            return replay;
        }
    }
}
