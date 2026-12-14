//! Damaged files are refused with an error, never a panic, and stay within the
//! limits. Each format's reference files are altered at random, the same way on
//! every run.

use std::{
    fs,
    io::{self, Cursor},
    panic,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use openpaintr_codecs::{CancelToken, Codec, Job, ReadLimits, Registry};

/// Altered files tried for each format.
const CASES: usize = 3000;
/// Reference files above this size would make the test slow.
const LARGEST_SEED: u64 = 64 * 1024;
const MAX_PIXELS: u64 = 1 << 22;

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit.max(1) as u64) as usize
    }
}

/// Changes a few things: cuts, flipped bits, extreme header values, noise, and
/// repeated or removed spans.
fn damage(seed: &[u8], random: &mut Random) -> Vec<u8> {
    let mut data = seed.to_vec();
    for _ in 0..1 + random.below(4) {
        if data.is_empty() {
            break;
        }
        let at = random.below(data.len());
        let in_header = random.below(data.len().min(600));
        match random.below(7) {
            0 => data.truncate(at),
            1 => data[at] ^= 1 << random.below(8),
            2 => {
                let values = [0_u32, 1, u32::MAX, 0x7fff_ffff, 0x8000, 0xffff, 0x1_0000];
                let value = values[random.below(values.len())].to_le_bytes();
                let length = [1, 2, 4][random.below(3)].min(data.len() - in_header);
                data[in_header..in_header + length].copy_from_slice(&value[..length]);
            }
            3 => {
                let length = random.below(64).min(data.len() - at);
                for byte in &mut data[at..at + length] {
                    *byte = random.below(256) as u8;
                }
            }
            4 => {
                let length = random.below(256).min(data.len() - at);
                let span = data[at..at + length].to_vec();
                let to = random.below(data.len());
                data.splice(to..to, span);
            }
            5 => {
                let length = random.below(128).min(data.len() - at);
                data.drain(at..at + length);
            }
            _ => data[in_header] = [0, 0xff, 0x7f, 0x80][random.below(4)],
        }
    }
    data
}

fn seeds(codec: &dyn Codec) -> io::Result<Vec<Vec<u8>>> {
    let extension = codec.format().extensions[0];
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let folders = [
        root.join(extension),
        root.join("images").join(extension),
        root.join("images").join("metadata"),
    ];
    let mut paths: Vec<PathBuf> = Vec::new();
    for folder in folders.iter().filter(|folder| folder.is_dir()) {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let own = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| codec.format().has_extension(ext));
            if own && fs::metadata(&path)?.len() <= LARGEST_SEED {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths.into_iter().map(fs::read).collect()
}

#[test]
fn damaged_files_are_refused_without_panicking() -> io::Result<()> {
    let registry = Registry::builtin();
    let codecs: Vec<&dyn Codec> = registry.readable().collect();
    thread::scope(|scope| -> io::Result<()> {
        let handles: Vec<_> = codecs
            .into_iter()
            .map(|codec| {
                scope.spawn(move || -> io::Result<()> {
                    let id = codec.format().id;
                    let seeds = seeds(codec)?;
                    assert!(!seeds.is_empty(), "{id} has no reference file");
                    let mut random = Random(0x9e37_79b9_7f4a_7c15);
                    let mut refused = 0;
                    for case in 0..CASES {
                        let data = damage(&seeds[random.below(seeds.len())], &mut random);
                        let started = Instant::now();
                        let outcome = panic::catch_unwind(panic::AssertUnwindSafe(|| {
                            let cancel = CancelToken::new();
                            let job = Job {
                                limits: ReadLimits {
                                    max_pixels: MAX_PIXELS,
                                    ..ReadLimits::default()
                                },
                                ..Job::new(&cancel)
                            };
                            codec.decode(&mut Cursor::new(&data), &job).map(|decoded| {
                                let (width, height) = decoded.document.dimensions();
                                u64::from(width)
                                    * u64::from(height)
                                    * decoded.document.layer_count() as u64
                            })
                        }));
                        // Keeps a failing file, to reproduce the failure.
                        let keep = || {
                            let path =
                                Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{id}-{case}"));
                            let _ = fs::write(&path, &data);
                            path
                        };
                        match outcome {
                            Ok(Ok(pixels)) => {
                                assert!(pixels <= MAX_PIXELS, "{id} case {case}: {pixels}")
                            }
                            Ok(Err(_)) => refused += 1,
                            Err(_) => {
                                panic!("{id} case {case} panicked; the file is {:?}", keep())
                            }
                        }
                        assert!(
                            started.elapsed() < Duration::from_secs(10),
                            "{id} case {case} was slow; the file is {:?}",
                            keep()
                        );
                    }
                    assert!(refused > 0, "{id}: no damage was noticed");
                    Ok(())
                })
            })
            .collect();
        for handle in handles {
            match handle.join() {
                Ok(result) => result?,
                Err(payload) => panic::resume_unwind(payload),
            }
        }
        Ok(())
    })
}
