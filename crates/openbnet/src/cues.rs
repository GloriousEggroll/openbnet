// SPDX-License-Identifier: GPL-3.0-or-later
//! The sounds of voice chat: joining, leaving, muting. Where the official
//! client is installed on this computer its own are played, out of its
//! files; openbnet ships none of them. Elsewhere short tones made here
//! stand in, rising for coming and falling for going.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Join,
    Leave,
    OtherJoins,
    OtherLeaves,
    /// The own microphone muted, or no longer.
    MicrophoneOff,
    MicrophoneOn,
    /// Someone else.
    OtherMuted,
    OtherHeard,
    TalkOn,
    TalkOff,
    Error,
}

impl Cue {
    #[cfg(test)]
    pub const ALL: [Cue; 11] = [
        Cue::Join,
        Cue::Leave,
        Cue::OtherJoins,
        Cue::OtherLeaves,
        Cue::MicrophoneOff,
        Cue::MicrophoneOn,
        Cue::OtherMuted,
        Cue::OtherHeard,
        Cue::TalkOn,
        Cue::TalkOff,
        Cue::Error,
    ];

    /// What the official client calls it.
    #[cfg_attr(test, allow(dead_code))]
    fn name(self) -> &'static str {
        match self {
            Cue::Join => "VoiceJoin",
            Cue::Leave => "VoiceLeave",
            Cue::OtherJoins => "VoiceJoinOther",
            Cue::OtherLeaves => "VoiceLeaveOther",
            Cue::MicrophoneOff => "VoiceMuteMic_On",
            Cue::MicrophoneOn => "VoiceMuteMic_Off",
            Cue::OtherMuted => "VoiceMuteOther_On",
            Cue::OtherHeard => "VoiceMuteOther_Off",
            Cue::TalkOn => "VoicePushToTalk_On",
            Cue::TalkOff => "VoicePushToTalk_Off",
            Cue::Error => "VoiceError",
        }
    }

    /// The tones made here: each a pitch in hertz and a length in seconds.
    fn tones(self) -> &'static [(f32, f32)] {
        match self {
            Cue::Join => &[(523.3, 0.09), (784.0, 0.16)],
            Cue::Leave => &[(784.0, 0.09), (523.3, 0.16)],
            Cue::OtherJoins => &[(659.3, 0.07), (880.0, 0.11)],
            Cue::OtherLeaves => &[(880.0, 0.07), (659.3, 0.11)],
            Cue::MicrophoneOff => &[(440.0, 0.06), (330.0, 0.09)],
            Cue::MicrophoneOn => &[(330.0, 0.06), (440.0, 0.09)],
            Cue::OtherMuted => &[(392.0, 0.08)],
            Cue::OtherHeard => &[(587.3, 0.08)],
            Cue::TalkOn => &[(880.0, 0.04)],
            Cue::TalkOff => &[(587.3, 0.04)],
            Cue::Error => &[(220.0, 0.12), (0.0, 0.04), (220.0, 0.16)],
        }
    }
}

const RATE: u32 = 44_100;

/// The sound as a file to play, made on first use. Reads and writes files:
/// not for the window's thread.
#[cfg_attr(test, allow(dead_code))]
pub fn file(cue: Cue, cache_dir: &Path) -> io::Result<PathBuf> {
    static OFFICIAL: OnceLock<Option<PathBuf>> = OnceLock::new();
    let official = OFFICIAL.get_or_init(|| official_client(&places()));
    let (kind, sound) = match official {
        Some(archive) => ("official", Some(archive)),
        None => ("own", None),
    };
    let kept = cache_dir.join("sounds").join(kind).join(format!("{}.wav", cue.name()));
    if kept.is_file() {
        return Ok(kept);
    }
    let theirs = sound.and_then(|archive| {
        let name = format!("resources\\sounds\\{}.wav", cue.name());
        plain(&openbnet_install::classic::file_in_archive(archive, &name).ok()?)
    });
    fs::create_dir_all(kept.parent().unwrap_or(cache_dir))?;
    fs::write(&kept, theirs.unwrap_or_else(|| made(cue.tones())))?;
    Ok(kept)
}

/// Where Windows programs commonly are on Linux: folders that have, or
/// whose folders have, a `drive_c`.
#[cfg_attr(test, allow(dead_code))]
fn places() -> Vec<PathBuf> {
    let Some(home) = std::env::home_dir() else { return Vec::new() };
    [
        "",
        "Games",
        ".local/share/bottles/bottles",
        ".var/app/com.usebottles.bottles/data/bottles/bottles",
        ".local/share/Steam/steamapps/compatdata",
    ]
    .into_iter()
    .map(|place| home.join(place))
    .collect()
}

/// The files of the newest official client in these places.
fn official_client(places: &[PathBuf]) -> Option<PathBuf> {
    let mut found: Vec<(u32, PathBuf)> = Vec::new();
    let folders = places.iter().filter_map(|place| fs::read_dir(place).ok()).flatten().flatten();
    for prefix in folders.map(|folder| folder.path()) {
        for prefix in [prefix.clone(), prefix.join("pfx")] {
            let client = prefix.join("drive_c/Program Files (x86)/Battle.net");
            for version in fs::read_dir(client).into_iter().flatten().flatten() {
                let name = version.file_name();
                let number = name.to_str().and_then(|name| name.strip_prefix("Battle.net."));
                let Some(number) = number.and_then(|number| number.parse().ok()) else { continue };
                let archive = version.path().join("Battle.net.mpq");
                if archive.is_file() {
                    found.push((number, archive));
                }
            }
        }
    }
    found.into_iter().max().map(|(_, archive)| archive)
}

/// A sound file with 16 bits to a sample and nothing but the sound, which
/// every player takes; some of the official ones have 24.
fn plain(wave: &[u8]) -> Option<Vec<u8>> {
    if wave.get(..4)? != b"RIFF" || wave.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut format, mut sound, mut at) = (None, None, 12);
    while let Some(head) = wave.get(at..at + 8) {
        let length = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
        let body = wave.get(at + 8..(at + 8 + length).min(wave.len()))?;
        match &head[..4] {
            b"fmt " => format = Some(body),
            b"data" => sound = Some(body),
            _ => {}
        }
        at += 8 + length + length % 2;
    }
    let (format, sound) = (format?, sound?);
    let number = |at: usize| Some(u16::from_le_bytes(format.get(at..at + 2)?.try_into().ok()?));
    let (kind, channels, bits) = (number(0)?, number(2)?, number(14)?);
    let rate = u32::from_le_bytes(format.get(4..8)?.try_into().ok()?);
    let samples: Vec<u8> = match (kind, bits) {
        (1, 16) => sound.to_vec(),
        // The upper two of the three bytes.
        (1, 24) => sound.chunks_exact(3).flat_map(|sample| [sample[1], sample[2]]).collect(),
        _ => return None,
    };
    Some(file_of(&samples, channels, rate))
}

/// Samples of 16 bits as a sound file.
fn file_of(samples: &[u8], channels: u16, rate: u32) -> Vec<u8> {
    let frame = channels * 2;
    let mut file = Vec::with_capacity(44 + samples.len());
    file.extend(b"RIFF");
    file.extend((36 + samples.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(channels.to_le_bytes());
    file.extend(rate.to_le_bytes());
    file.extend((rate * u32::from(frame)).to_le_bytes());
    file.extend(frame.to_le_bytes());
    file.extend(16u16.to_le_bytes());
    file.extend(b"data");
    file.extend((samples.len() as u32).to_le_bytes());
    file.extend(samples);
    file
}

/// Soft tones one after the other, with no clicks at their ends.
fn made(tones: &[(f32, f32)]) -> Vec<u8> {
    let mut samples = Vec::new();
    for &(pitch, seconds) in tones {
        let count = (seconds * RATE as f32) as usize;
        for n in 0..count {
            let time = n as f32 / RATE as f32;
            let left = (count - n) as f32 / RATE as f32;
            let loud = (time / 0.005).min(left / 0.03).min(1.0) * 0.3;
            let wave = (time * pitch * std::f32::consts::TAU).sin();
            samples.extend(((wave * loud * f32::from(i16::MAX)) as i16).to_le_bytes());
        }
    }
    file_of(&samples, 1, RATE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_of_24_bits_become_16() {
        let mut wave = b"RIFF\0\0\0\0WAVEJUNK\x03\0\0\0abc\0fmt \x10\0\0\0".to_vec();
        wave.extend([1, 0, 1, 0]);
        wave.extend(RATE.to_le_bytes());
        wave.extend([0; 4]);
        wave.extend([3, 0, 24, 0]);
        wave.extend(b"data\x06\0\0\0\x01\x02\x03\x04\x05\x06");
        let found = plain(&wave).unwrap();
        assert_eq!(&found[found.len() - 4..], [2, 3, 5, 6]);
        assert_eq!(plain(&found), Some(found.clone()), "and those stay as they are");
        assert_eq!(plain(b"something else entirely"), None);
        assert_eq!(plain(b"RIFF"), None);
    }

    #[test]
    fn every_cue_has_tones_of_its_own() {
        for cue in Cue::ALL {
            let sound = made(cue.tones());
            assert!(plain(&sound).is_some() && sound.len() > 1000, "{cue:?}");
            assert_eq!(Cue::ALL.iter().filter(|other| other.tones() == cue.tones()).count(), 1);
        }
    }

    #[test]
    fn the_newest_official_client_is_found() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(official_client(&[dir.path().to_path_buf()]), None);
        for (prefix, version) in [("one", "900"), ("two/pfx", "1800")] {
            let folder = format!("{prefix}/drive_c/Program Files (x86)/Battle.net/Battle.net.{version}");
            let folder = dir.path().join(folder);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("Battle.net.mpq"), "").unwrap();
        }
        let found = official_client(&[dir.path().to_path_buf()]).unwrap();
        assert!(found.to_string_lossy().contains("two/pfx"));
    }
}
