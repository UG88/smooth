//! Short original UI cues. No audio files, permanent audio thread or open device while idle.
use smooth_core::config::Alerts;
use std::f32::consts::TAU;
use windows::core::PCSTR;
use windows::Win32::Media::Audio::{PlaySoundA, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_SYNC};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Start,
    Pause,
    Reset,
    Timer,
    Focus,
    Event,
    Message,
}

impl Cue {
    pub fn enabled(self, a: &Alerts) -> bool {
        a.sounds
            && !a.do_not_disturb
            && match self {
                Self::Start | Self::Pause | Self::Reset => a.stopwatch_sounds,
                Self::Timer | Self::Focus => a.timer_sounds,
                Self::Event => a.event_sounds,
                Self::Message => a.message_sounds,
            }
    }

    // Each pulse is (onset in ms, length in ms, frequency in Hz, amplitude).
    fn pulses(self) -> &'static [(usize, usize, f32, f32)] {
        match self {
            Self::Start => &[(0, 85, 830.0, 0.23), (48, 105, 1245.0, 0.16)],
            Self::Pause => &[(0, 95, 660.0, 0.21), (55, 105, 440.0, 0.16)],
            Self::Reset => &[(0, 125, 340.0, 0.22)],
            Self::Timer => &[(0, 240, 1030.0, 0.29), (185, 240, 1030.0, 0.29), (370, 420, 1030.0, 0.27)],
            Self::Focus => &[(0, 1050, 488.0, 0.25), (8, 860, 732.0, 0.18), (30, 760, 980.0, 0.09)],
            Self::Event => &[(0, 460, 912.0, 0.25), (165, 720, 684.0, 0.26)],
            Self::Message => &[(0, 210, 1170.0, 0.15), (12, 240, 780.0, 0.13)],
        }
    }

    fn wave(self) -> Vec<u8> {
        const RATE: u32 = 24000;
        let per_ms = RATE as usize / 1000;
        let pulses = self.pulses();
        let n = pulses.iter().map(|(start, len, ..)| start + len).max().unwrap() * per_ms;
        let mut pcm = vec![0.0f32; n];
        for &(start, len, hz, amp) in pulses {
            let samples = &mut pcm[start * per_ms..(start + len) * per_ms];
            let last = (samples.len() - 1) as f32;
            for (i, sample) in samples.iter_mut().enumerate() {
                let t = i as f32 / RATE as f32;
                let fade = (t / 0.005).min(1.0) * (1.0 - i as f32 / last).powi(3);
                let phase = TAU * t * hz;
                *sample += amp * fade * (phase.sin() + 0.15 * (phase * 2.01).sin());
            }
        }
        let bytes = (n * 2) as u32;
        let mut wav = Vec::with_capacity(44 + bytes as usize);
        wav.extend(b"RIFF");
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]); // PCM, mono
        wav.extend(RATE.to_le_bytes());
        wav.extend((RATE * 2).to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        for sample in pcm {
            wav.extend(((sample * i16::MAX as f32) as i16).to_le_bytes());
        }
        wav
    }

    fn alarm_wave(self) -> Vec<u8> {
        let mut wav = self.wave();
        let second = u32::from_le_bytes(wav[28..32].try_into().unwrap()) as usize;
        wav.resize(44 + second, 0);
        for _ in 1..4 {
            wav.extend_from_within(44..44 + second);
        }
        let bytes = (wav.len() - 44) as u32;
        wav[4..8].copy_from_slice(&(36 + bytes).to_le_bytes());
        wav[40..44].copy_from_slice(&bytes.to_le_bytes());
        wav
    }

    pub fn play(self, ring: bool) {
        use std::sync::OnceLock;
        // WinMM may retain this buffer until playback completes or is cancelled.
        static CUES: [[OnceLock<Vec<u8>>; 7]; 2] = [const { [const { OnceLock::new() }; 7] }; 2];
        let wav = CUES[ring as usize][self as usize].get_or_init(|| if ring { self.alarm_wave() } else { self.wave() });
        play_wave(wav);
    }
}

fn play_wave(wav: &'static [u8]) -> bool {
    unsafe { PlaySoundA(PCSTR(wav.as_ptr()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT).as_bool() }
}

pub fn silence() {
    unsafe {
        let _ = PlaySoundA(PCSTR::null(), None, SND_SYNC);
    }
}

#[test]
fn alarms_have_four_one_second_bursts() {
    for cue in [Cue::Timer, Cue::Focus, Cue::Event] {
        let wav = cue.alarm_wave();
        assert_eq!(wav.len(), 44 + 192000);
        assert_eq!(&wav[40..44], &192000u32.to_le_bytes());
        for segment in wav[44..].as_chunks::<48000>().0 {
            assert_eq!(segment, &wav[44..48044]);
            assert!(segment.iter().any(|x| *x != 0));
        }
    }
}

#[test]
#[ignore = "needs a working Windows audio endpoint"]
fn windows_accepts_the_cue_format() {
    static SILENT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    assert!(play_wave(SILENT.get_or_init(|| {
        let mut w = Cue::Timer.alarm_wave();
        w[44..].fill(0);
        w
    })));
    silence();
}

#[test]
fn alert_preferences_gate_each_sound() {
    let mut a = Alerts::default();
    assert!(!Cue::Message.enabled(&a));
    assert!(Cue::Timer.enabled(&a) && Cue::Focus.enabled(&a) && Cue::Event.enabled(&a));
    a.stopwatch_sounds = false;
    assert!(!Cue::Pause.enabled(&a) && !Cue::Start.enabled(&a) && !Cue::Reset.enabled(&a));
    a.message_sounds = true;
    a.do_not_disturb = true;
    assert!(!Cue::Message.enabled(&a) && !Cue::Timer.enabled(&a));
    a.do_not_disturb = false;
    a.sounds = false;
    assert!(!Cue::Message.enabled(&a) && !Cue::Focus.enabled(&a) && !Cue::Event.enabled(&a));
}

#[test]
fn cues_are_distinct_and_fade_to_silence() {
    let mut waves = std::collections::HashSet::new();
    for cue in [Cue::Start, Cue::Pause, Cue::Reset, Cue::Timer, Cue::Focus, Cue::Event, Cue::Message] {
        let wave = cue.wave();
        assert_eq!(u32::from_le_bytes(wave[40..44].try_into().unwrap()) as usize, wave.len() - 44);
        let (samples, rest) = wave[44..].as_chunks::<2>();
        assert!(rest.is_empty() && samples[0] == [0; 2] && samples.last() == Some(&[0; 2]));
        let peak = samples.iter().map(|s| i16::from_le_bytes(*s).unsigned_abs()).max().unwrap();
        assert!((2000..20000).contains(&peak));
        assert!(waves.insert(wave));
    }
}
