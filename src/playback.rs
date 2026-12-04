use std::cmp::min;
use std::sync::atomic::AtomicU32;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, TryRecvError},
};

use cpal::traits::StreamTrait;
use cpal::{
    Stream,
    traits::{DeviceTrait, HostTrait},
};

#[derive(Debug)]
pub enum PlaybackError {
    Stream(cpal::Error),
}

impl From<cpal::Error> for PlaybackError {
    fn from(err: cpal::Error) -> Self {
        Self::Stream(err)
    }
}

pub struct Playback {
    pub stream: Stream,
}

impl Playback {
    pub fn new(
        sample_rate: u32,
        quit: Arc<AtomicBool>,
        finished: Arc<AtomicBool>,
        rx: Receiver<Vec<f32>>,
        queue_counter: Arc<AtomicU32>,
    ) -> Result<Self, PlaybackError> {
        let device = cpal::default_host()
            .default_output_device()
            .expect("no output device found");
        let stream_config = device
            .supported_output_configs()
            .expect("no supported output configs")
            .find_map(|config| config.try_with_sample_rate(sample_rate))
            .expect("no compatible stream config");
        let mut sp = SampleProvider {
            frames: vec![],
            receiver: rx,
            queue_counter,
        };
        let stream = device.build_output_stream(
            stream_config.into(),
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                data_callback(data, &mut sp, &quit, &finished)
            },
            move |err| panic!("{err}"),
            None,
        )?;

        Ok(Self { stream })
    }

    pub fn play(&self) -> Result<(), PlaybackError> {
        Ok(self.stream.play()?)
    }

    pub fn pause(&self) -> Result<(), PlaybackError> {
        Ok(self.stream.pause()?)
    }
}

fn data_callback<T: Copy>(
    data: &mut [T],
    sp: &mut SampleProvider<T>,
    quit: &Arc<AtomicBool>,
    finished: &Arc<AtomicBool>,
) {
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
}

struct SampleProvider<T> {
    frames: Vec<T>,
    receiver: Receiver<Vec<T>>,
    queue_counter: Arc<AtomicU32>,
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
        self.queue_counter.fetch_sub(1, Ordering::Relaxed);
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
