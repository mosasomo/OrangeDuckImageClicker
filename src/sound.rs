//! Short tones generated in memory, played without holding up the clicker.
use windows_sys::Win32::Media::Audio::*;

#[derive(Clone, Copy)]
pub enum Sound { On, Off, Found, Click, GameFound, GameLost }

const RATE: u32 = 44_100;

/// (frequency in Hz, length in ms) notes for each sound.
fn notes(s: Sound) -> &'static [(f32, u32)] {
    match s {
        Sound::On => &[(660.0, 70), (990.0, 110)],
        Sound::Off => &[(660.0, 70), (440.0, 110)],
        // Kept shorter than a press, so the click sound does not cut it off.
        Sound::Found => &[(1320.0, 65)],
        Sound::Click => &[(880.0, 45)],
        Sound::GameFound => &[(523.0, 70), (659.0, 70), (784.0, 120)],
        Sound::GameLost => &[(392.0, 140), (294.0, 220)],
    }
}

fn wav(s: Sound, volume: u32) -> Vec<u8> {
    let mut pcm: Vec<u8> = Vec::new();
    for &(hz, ms) in notes(s) {
        let n = RATE * ms / 1000;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            // Quick fade in and a smooth fade out avoid clicks in the audio.
            let env = (i as f32 / 130.0).min(1.0) * (1.0 - i as f32 / n as f32);
            let v = (t * hz * std::f32::consts::TAU).sin() * env * volume as f32 / 100.0 * 0.6;
            pcm.extend(((v * 32767.0) as i16).to_le_bytes());
        }
    }
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend(b"RIFF");
    w.extend((36 + pcm.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(RATE.to_le_bytes());
    w.extend((RATE * 2).to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend((pcm.len() as u32).to_le_bytes());
    w.extend(pcm);
    w
}

pub struct Player { volume: u32, wavs: Vec<Vec<u8>> }

impl Player {
    pub fn new(volume: u32) -> Self {
        use Sound::*;
        Player { volume, wavs: [On, Off, Found, Click, GameFound, GameLost].map(|s| wav(s, volume)).into() }
    }

    pub fn set_volume(&mut self, volume: u32) {
        if volume != self.volume { *self = Player::new(volume); }
    }

    pub fn play(&self, s: Sound) -> bool { self.start(s, SND_ASYNC) }

    /// Waits until the sound has finished.
    pub fn play_fully(&self, s: Sound) { self.start(s, SND_SYNC); }

    fn start(&self, s: Sound, mode: u32) -> bool {
        unsafe { PlaySoundA(self.wavs[s as usize].as_ptr(), std::ptr::null_mut(), SND_MEMORY | SND_NODEFAULT | mode) != 0 }
    }
}

impl Drop for Player {
    /// Stops playback before the memory it reads from is freed.
    fn drop(&mut self) { unsafe { PlaySoundA(std::ptr::null(), std::ptr::null_mut(), 0); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_accepts_every_sound() {
        let p = Player::new(0); // silent
        for s in [Sound::On, Sound::Off, Sound::Found, Sound::Click, Sound::GameFound, Sound::GameLost] {
            assert!(p.start(s, SND_SYNC));
        }
    }
}
