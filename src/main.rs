use std::{
    cmp::min,
    env,
    error::Error,
    fs::{self, File},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    thread::{self, sleep},
    time::Duration,
};

use crossterm::event::{self, Event, KeyCode, KeyEvent};

use cpal::{
    Device, SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use symphonia::core::{
    audio::{AmbisonicBFormat::P, Audio, GenericAudioBufferRef},
    codecs::audio::{AudioDecoder, AudioDecoderOptions},
    errors::Error as SymphoniaError,
    formats::{FormatOptions, FormatReader, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
};

const MP3_FRAMES_PER_PACKET: usize = 1152;
const SLACK_SECONDS: f32 = 0.5;

#[derive(Debug)]
enum PlayerError {
    ArgumentError,
    SymphoniaError(SymphoniaError),
    IoError(std::io::Error),
}

impl From<SymphoniaError> for PlayerError {
    fn from(err: SymphoniaError) -> Self {
        PlayerError::SymphoniaError(err)
    }
}

impl From<std::io::Error> for PlayerError {
    fn from(err: std::io::Error) -> Self {
        PlayerError::IoError(err)
    }
}

fn main() -> Result<(), PlayerError> {
    let args: Vec<String> = env::args().collect();
    let path = args.get(1).ok_or(PlayerError::ArgumentError)?;
    let file = fs::File::open(path).expect("failed to open file");

    let mut audio_source = build_audio_source(file)?;

    let device = cpal::default_host()
        .default_output_device()
        .expect("not ouput device");
    let stream_config = get_stream_config(&device, audio_source.sample_rate)?;

    let buf_size: usize =
        (SLACK_SECONDS * audio_source.sample_rate as f32 / MP3_FRAMES_PER_PACKET as f32) as usize;

    let (tx, rx) = channel::<Vec<f32>>();
    let finished = Arc::new(AtomicBool::new(false));
    let finished_cb = Arc::clone(&finished);

    let quit = Arc::new(AtomicBool::new(false));
    let quit_cb = Arc::clone(&quit);
    let quit_player = Arc::clone(&quit);

    let stream = build_stream(&device, stream_config, finished_cb, quit_cb, rx);

    let paused = Arc::new(AtomicBool::new(false));
    let paused_th = Arc::clone(&paused);

    let th_player = thread::spawn(move || {
        let _ = decode_and_send(&mut audio_source, &tx, quit_player);
        tx
    });

    let th_playback_state = thread::spawn(move || {
        loop {
            if paused_th.load(Ordering::Relaxed) {
                let _ = stream.pause();
            } else {
                let _ = stream.play();
            }
        }
    });

    crossterm::terminal::enable_raw_mode()?;

    let _ = input_loop(paused, quit);

    crossterm::terminal::disable_raw_mode()?;

    let tx = th_player.join().expect("error with returned tx");
    println!("finishing");
    finish(tx, &finished);

    Ok(())
}

fn input_loop(paused: Arc<AtomicBool>, quit: Arc<AtomicBool>) -> Result<(), PlayerError> {
    while let Some(key_event) = event::read()?.as_key_press_event() {
        match key_event.code.as_char().expect("error reading char") {
            ' ' => {
                println!("pausing");
                paused.store(!paused.load(Ordering::Relaxed), Ordering::Relaxed);
            }
            'q' => {
                quit.store(true, Ordering::Relaxed);
                break;
            }
            _ => {
                println!("unregistered char");
            }
        }
    }
    Ok(())
}

struct AudioSource {
    decoder: Box<dyn AudioDecoder>,
    format_reader: Box<dyn FormatReader>,
    sample_rate: u32,
    track_id: u32,
}

fn build_audio_source(file: File) -> Result<AudioSource, PlayerError> {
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
    let sample_rate = codec_params.sample_rate.expect("no sample rate found");

    let dec_opts: AudioDecoderOptions = Default::default();
    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(codec_params, &dec_opts)
        .expect("error building audio decoder");

    Ok(AudioSource {
        decoder,
        format_reader,
        sample_rate,
        track_id,
    })
}

fn get_stream_config(
    device: &Device,
    sample_rate: u32,
) -> Result<SupportedStreamConfig, PlayerError> {
    let mut supported_configs_range = device
        .supported_output_configs()
        .expect("error while querying configs");
    let supported_config: SupportedStreamConfig = supported_configs_range
        .find_map(|config| config.try_with_sample_rate(sample_rate))
        .expect("no supported config");

    Ok(supported_config)
}

fn build_stream(
    device: &Device,
    stream_config: SupportedStreamConfig,
    finished: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
    rx: Receiver<Vec<f32>>,
) -> cpal::Stream {
    let mut sp = SampleProvider {
        frames: vec![],
        receiver: rx,
    };

    let stream: cpal::Stream = device
        .build_output_stream(
            stream_config.into(),
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                if !quit.load(Ordering::Relaxed) {
                    match sp.write_to_buffer(data) {
                        Ok(()) => {}
                        Err(TryRecvError::Disconnected) => {
                            finished.store(true, Ordering::Relaxed);
                        }
                        Err(TryRecvError::Empty) => {}
                    }
                } else {
                    finished.store(true, Ordering::Relaxed);
                }
            },
            move |err| panic!("{err}"),
            None,
        )
        .expect("error building stream");

    stream
}

fn finish(tx: Sender<Vec<f32>>, finished: &Arc<AtomicBool>) {
    drop(tx);
    while !finished.load(Ordering::Relaxed) {
        sleep(Duration::from_millis(5));
    }
}

fn decode_and_send(
    audio_source: &mut AudioSource,
    tx: &Sender<Vec<f32>>,
    quit: Arc<AtomicBool>,
) -> Result<(), PlayerError> {
    while let Some(packet) = audio_source.format_reader.next_packet()? {
        if quit.load(Ordering::Relaxed) {
            break;
        }
        if packet.track_id != audio_source.track_id {
            continue;
        }

        let buf = audio_source
            .decoder
            .decode(&packet)
            .expect("error decoding");

        match buf {
            GenericAudioBufferRef::F32(buf) => {
                let left = &buf.plane(0).expect("error getting plane");
                let right = &buf.plane(1).expect("error getting plane");
                let mut samples_interleaved = Vec::with_capacity(left.len() * 2);
                for i in 0..left.len() {
                    samples_interleaved.push(left[i]);
                    samples_interleaved.push(right[i]);
                }
                tx.send(samples_interleaved).unwrap();
            }
            _ => {}
        }
    }
    Ok(())
}

struct SampleProvider<T> {
    frames: Vec<T>,
    receiver: Receiver<Vec<T>>,
}

impl<T: Copy> SampleProvider<T> {
    fn write_to_buffer(&mut self, data: &mut [T]) -> Result<(), TryRecvError> {
        let mut n_copied = 0;
        if !self.frames.is_empty() {
            n_copied = self.copy_and_stash(data, 0);
        }

        if n_copied == data.len() {
            return Ok(());
        }

        self.frames = self.receiver.try_recv()?;
        _ = self.copy_and_stash(data, n_copied);

        Ok(())
    }

    fn copy_and_stash(&mut self, dest: &mut [T], at: usize) -> usize {
        let n_copy = min(dest.len() - at, self.frames.len());
        dest[at..at + n_copy].copy_from_slice(&self.frames[..n_copy]);
        self.frames.drain(..n_copy);
        n_copy
    }
}
