//! Sound as it comes in, and when it is worth hearing.
//!
//! The words of a stretch are asked for anew as it grows, so what was
//! misheard at first is put right by what follows, and names of the project
//! count from the first word. A long stretch is settled at a pause.

use crate::helper::Heard;

const RATE: usize = 16_000;
/// 20 ms.
const FRAME: usize = RATE / 50;
/// Kept before the first word.
const BEFORE: usize = RATE * 3 / 10;
/// Silence after a word that is heard along with it: models want an end.
const AFTER: usize = RATE * 3 / 10;
/// Above this many times the noise of the room somebody speaks.
const OVER: f32 = 3.0;
const FAINTEST: f32 = 0.003;
/// Settled after such a pause; sooner when the stretch is long.
const PAUSE: usize = 75;
const SHORT_PAUSE: usize = 22;
const LONG: usize = RATE * 12;
/// Never longer than this in one piece.
const LONGEST: usize = RATE * 28;

/// Asks the engine.
pub type Hear<'a> = dyn FnMut(&[f32]) -> Result<String, String> + 'a;

#[derive(Debug)]
pub struct Ear {
    done: String,
    now: String,
    sound: Vec<f32>,
    /// Samples not yet a whole frame of `loud`.
    looked: usize,
    /// How loud the room is by itself.
    room: f32,
    /// Somebody has spoken in this stretch.
    spoke: bool,
    /// Frames since the last loud one.
    quiet: usize,
    ever: bool,
    /// Where the sound ended when it was last heard.
    heard: usize,
    /// An odd byte of the message before.
    half: Option<u8>,
}

impl Default for Ear {
    fn default() -> Self {
        Self {
            done: String::new(),
            now: String::new(),
            sound: Vec::new(),
            looked: 0,
            room: 0.002,
            spoke: false,
            quiet: 0,
            ever: false,
            heard: 0,
            half: None,
        }
    }
}

fn loudness(frame: &[f32]) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let n = frame.len().max(1) as f32;
    (frame.iter().map(|x| x * x).sum::<f32>() / n).sqrt()
}

impl Ear {
    /// Takes more sound and says what is understood so far.
    ///
    /// # Errors
    /// What the engine says.
    pub fn more(&mut self, bytes: &[u8], hear: &mut Hear<'_>) -> Result<Heard, String> {
        let mut all = Vec::with_capacity(bytes.len() + 1);
        all.extend(self.half.take());
        all.extend_from_slice(bytes);
        let (pairs, rest) = all.as_chunks::<2>();
        self.sound.extend(
            pairs
                .iter()
                .map(|p| f32::from(i16::from_le_bytes(*p)) / 32_768.0),
        );
        self.half = rest.first().copied();
        self.look();
        if !self.spoke {
            // Only the last moment of silence is of use.
            let drop = self.looked.saturating_sub(BEFORE);
            self.sound.drain(..drop);
            self.looked -= drop;
            return Ok(self.told());
        }
        let silent = self.quiet * FRAME;
        // After a word a little silence is heard once; more of it says nothing new.
        let end = self.sound.len() - silent.saturating_sub(AFTER).min(self.sound.len());
        if end > self.heard {
            self.now = hear(self.sound.get(..end).unwrap_or_default())?;
            self.heard = end;
        }
        let long = self.sound.len();
        if self.quiet >= PAUSE || (long >= LONG && self.quiet >= SHORT_PAUSE) || long >= LONGEST {
            self.settle();
        }
        Ok(self.told())
    }

    /// Hears what is left and is done.
    ///
    /// # Errors
    /// What the engine says.
    pub fn end(&mut self, hear: &mut Hear<'_>) -> Result<Heard, String> {
        if self.spoke {
            self.sound.resize(self.sound.len() + AFTER, 0.0);
            self.now = hear(&self.sound)?;
        }
        self.settle();
        let h = self.told();
        *self = Self::default();
        Ok(h)
    }

    fn look(&mut self) {
        while let Some(f) = self.sound.get(self.looked..self.looked + FRAME) {
            let l = loudness(f);
            self.looked += FRAME;
            if l > (self.room * OVER).max(FAINTEST) {
                self.spoke = true;
                self.ever = true;
                self.quiet = 0;
            } else {
                self.quiet += 1;
            }
            // Down at once, up slowly: a voice is not taken for the room.
            self.room = if l < self.room {
                self.room * 0.7 + l * 0.3
            } else {
                (self.room * 1.002).min(l)
            };
        }
    }

    fn settle(&mut self) {
        let now = std::mem::take(&mut self.now);
        if !now.is_empty() {
            if !self.done.is_empty() {
                self.done.push(' ');
            }
            self.done.push_str(&now);
        }
        self.sound.clear();
        self.looked = 0;
        self.heard = 0;
        self.spoke = false;
    }

    fn told(&self) -> Heard {
        Heard {
            done: self.done.clone(),
            now: self.now.clone(),
            quiet_ms: if self.ever {
                u64::try_from(self.quiet * 20).unwrap_or(0)
            } else {
                0
            },
            error: None,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn bytes(ms: usize, loud: i16) -> Vec<u8> {
        (0..ms * 16)
            .flat_map(|i| (if i % 8 < 4 { loud } else { -loud }).to_le_bytes())
            .collect()
    }

    #[test]
    fn silence_is_not_heard_and_a_pause_settles() {
        let mut asked = Vec::new();
        let mut ear = Ear::default();
        let mut hear = |s: &[f32]| {
            asked.push(s.len() / 16);
            Ok(format!("words{}", asked.len()))
        };
        assert_eq!(
            ear.more(&bytes(1000, 20), &mut hear).unwrap(),
            Heard::default()
        );
        let h = ear.more(&bytes(400, 6000), &mut hear).unwrap();
        assert_eq!((h.done.as_str(), h.now.as_str()), ("", "words1"));
        let h = ear.more(&bytes(500, 20), &mut hear).unwrap();
        assert_eq!((h.now.as_str(), h.quiet_ms), ("words2", 500));
        // More silence is not worth asking again, until it settles.
        let h = ear.more(&bytes(500, 20), &mut hear).unwrap();
        assert_eq!(h.now, "words2");
        let h = ear.more(&bytes(600, 20), &mut hear).unwrap();
        assert_eq!((h.done.as_str(), h.now.as_str()), ("words2", ""));
        ear.more(&bytes(300, 6000), &mut hear).unwrap();
        let h = ear.end(&mut hear).unwrap();
        assert_eq!(h.done, "words2 words4");
        assert_eq!(asked.len(), 4);
        // What came before the first word is cut to a moment.
        assert!(asked.first().is_some_and(|ms| *ms <= 720), "{asked:?}");
    }

    #[test]
    fn a_long_speech_is_taken_in_pieces() {
        let mut longest = 0;
        let mut ear = Ear::default();
        let mut hear = |s: &[f32]| {
            longest = longest.max(s.len());
            Ok("x".to_owned())
        };
        for _ in 0..70 {
            // No pause long enough to settle at.
            ear.more(&bytes(900, 6000), &mut hear).unwrap();
            ear.more(&bytes(100, 20), &mut hear).unwrap();
        }
        let h = ear.end(&mut hear).unwrap();
        assert!(h.done.split(' ').count() >= 3);
        assert!(longest <= LONGEST + RATE + AFTER);
    }
}
