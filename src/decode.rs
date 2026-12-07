use std::{
    fs::File,
    sync::{
        Arc, Barrier, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed},
        mpsc::Sender,
    },
};

use symphonia::core::{
    audio::{Audio, GenericAudioBufferRef},
    codecs::audio::{AudioDecoder, AudioDecoderOptions},
    errors::Error as SymphoniaError,
    formats::{FormatOptions, FormatReader, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
};

use crate::{state::PlaybackState::Idle, track::Track};

#[derive(Debug)]
pub enum DecodeError {
    SymphoniaError(SymphoniaError),
}

impl From<SymphoniaError> for DecodeError {
    fn from(err: SymphoniaError) -> Self {
        Self::SymphoniaError(err)
    }
}

pub struct AudioWriter {
    audio_source: Option<AudioSource>,
    track: Arc<Mutex<Option<Track>>>,
    last_track: Option<String>,
    state: Arc<AtomicU8>,
    tx: Sender<Vec<f32>>,
    queue_count: Arc<AtomicU32>,
    queue_depth: u32,
    skip_flag: Arc<AtomicBool>,
    barrier: Arc<Barrier>,
}

impl AudioWriter {
    pub fn new(
        track: Arc<Mutex<Option<Track>>>,
        state: Arc<AtomicU8>,
        tx: Sender<Vec<f32>>,
        queue_count: Arc<AtomicU32>,
        queue_depth: u32,
        skip_flag: Arc<AtomicBool>,
        barrier: Arc<Barrier>,
    ) -> Self {
        Self {
            audio_source: None,
            track,
            last_track: None,
            state,
            tx,
            queue_count,
            queue_depth,
            skip_flag,
            barrier,
        }
    }

    pub fn run_decode_loop(&mut self) {
        loop {
            if self.skip_flag.load(Relaxed) {
                let _ = self.load_track();
                self.barrier.wait();
                self.barrier.wait();
            }
            if self.queue_count.load(Relaxed) >= self.queue_depth {
                continue;
            }
            match self.next_chunk().expect("error reading next chunk") {
                Some(chunk) => {
                    let _ = self.tx.send(chunk);
                    self.queue_count.fetch_add(1, Relaxed);
                }
                // None => self.state.store(Idle as u8, Relaxed),
                None => {}
            }
        }
    }

    pub fn load_track(&mut self) -> Result<(), DecodeError> {
        let track = {
            let guard = self.track.lock().expect("error unlocking mutex");
            match &*guard {
                Some(track) => track.path(),
                None => return Ok(()),
            }
        };
        self.audio_source = Some(AudioSource::new(&track)?);
        self.last_track = Some(track);
        Ok(())
    }

    pub fn next_chunk(&mut self) -> Result<Option<Vec<f32>>, DecodeError> {
        match self.audio_source.as_mut() {
            Some(source) => Ok(source.next_chunk()?),
            None => Ok(None),
        }
    }
}

struct AudioSource {
    decoder: Box<dyn AudioDecoder>,
    format_reader: Box<dyn FormatReader>,
    track_id: u32,
}

impl AudioSource {
    pub fn new(path: &String) -> Result<Self, DecodeError> {
        let file = File::open(path).expect("failed to open file");
        let mss = MediaSourceStream::new(Box::new(file), Default::default());

        let mut hint = Hint::new();

        let meta_opts: MetadataOptions = Default::default();
        let fmt_opts: FormatOptions = Default::default();

        let format_reader = symphonia::default::get_probe()
            .probe(&hint, mss, fmt_opts, meta_opts)
            .expect("error probing");

        let track = format_reader
            .default_track(TrackType::Audio)
            .expect("no audio track found");
        let track_id = track.id;

        let codec_params = track
            .codec_params
            .as_ref()
            .expect("error getting codec params")
            .audio()
            .expect("error getting audio codec params");

        let dec_opts: AudioDecoderOptions = Default::default();
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(codec_params, &dec_opts)
            .expect("error building audio decoder");

        Ok(Self {
            decoder,
            format_reader,
            track_id,
        })
    }

    pub fn next_chunk(&mut self) -> Result<Option<Vec<f32>>, DecodeError> {
        let packet = loop {
            match self.format_reader.next_packet()? {
                Some(packet) => {
                    if packet.track_id == self.track_id {
                        break packet;
                    }
                }
                None => return Ok(None),
            };
        };

        let chunk = self.decoder.decode(&packet).expect("error decoding");

        Ok(match chunk {
            GenericAudioBufferRef::F32(chunk) => {
                let left = &chunk.plane(0).expect("error getting plane");
                let right = &chunk.plane(1).expect("error getting plane");
                let mut samples_interleaved = Vec::with_capacity(left.len() * 2);
                for i in 0..left.len() {
                    samples_interleaved.push(left[i]);
                    samples_interleaved.push(right[i]);
                }
                Some(samples_interleaved)
            }
            _ => unreachable!("erm that's not f32"),
        })
    }
}
