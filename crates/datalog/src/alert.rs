#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tone {
    Played,
    NoDevice(String),
}

impl Tone {
    pub fn played(&self) -> bool {
        matches!(self, Tone::Played)
    }
}

pub const TONE_HZ: u32 = 1200;
pub const TONE_MS: u32 = 150;
pub const NO_SOUND_NOTICE: &str = "no sound device, alerts are visual only";

pub fn tone_wav(hz: u32, ms: u32) -> Vec<u8> {
    let rate = 22050u32;
    let count = rate * ms / 1000;
    let fade = (rate / 200).max(1);
    let mut pcm = Vec::with_capacity(count as usize * 2);
    for i in 0..count {
        let phase = 2.0 * std::f32::consts::PI * hz as f32 * i as f32 / rate as f32;
        let edge = i.min(count - 1 - i).min(fade) as f32 / fade as f32;
        let v = (phase.sin() * edge * 0.6 * i16::MAX as f32) as i16;
        pcm.extend_from_slice(&v.to_le_bytes());
    }
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    wav.extend_from_slice(&pcm);
    wav
}

pub const MUTE_VAR: &str = "VEHICLEBENCH_NO_SOUND";

pub type TonePlayer = fn(u32, u32) -> bool;

static PLAYER: std::sync::RwLock<Option<TonePlayer>> = std::sync::RwLock::new(None);

pub fn set_tone_player(player: TonePlayer) {
    *PLAYER.write().unwrap_or_else(|e| e.into_inner()) = Some(player);
}

pub fn muted() -> bool {
    std::env::var(MUTE_VAR).is_ok_and(|v| !v.is_empty() && v != "0")
}

pub fn beep() -> Tone {
    let player = *PLAYER.read().unwrap_or_else(|e| e.into_inner());
    if let Some(player) = player {
        return if player(TONE_HZ, TONE_MS) {
            Tone::Played
        } else {
            Tone::NoDevice(NO_SOUND_NOTICE.into())
        };
    }
    if muted() {
        return Tone::NoDevice(NO_SOUND_NOTICE.into());
    }
    if system_tone(TONE_HZ, TONE_MS) {
        Tone::Played
    } else {
        Tone::NoDevice(NO_SOUND_NOTICE.into())
    }
}

#[cfg(windows)]
fn system_tone(hz: u32, ms: u32) -> bool {
    unsafe { windows_sys::Win32::System::Diagnostics::Debug::Beep(hz, ms) != 0 }
}

#[cfg(not(windows))]
fn system_tone(hz: u32, ms: u32) -> bool {
    use std::io::Write;
    let wav = tone_wav(hz, ms);
    let players: [(&str, &[&str]); 3] = [
        ("aplay", &["-q", "-t", "wav", "-"]),
        ("pw-play", &["-"]),
        ("paplay", &["-"]),
    ];
    for (program, args) in players {
        if play_with(program, args, &wav) {
            return true;
        }
    }
    let mut out = std::io::stdout();
    let _ = out.write_all(b"\x07").and_then(|_| out.flush());
    false
}

#[cfg(not(windows))]
fn play_with(program: &str, args: &[&str], wav: &[u8]) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(wav);
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}
