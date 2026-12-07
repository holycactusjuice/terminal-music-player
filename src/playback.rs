use std::cmp::min;
use std::sync::Barrier;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{
    Arc,
    atomic::Ordering,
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
        rx: Receiver<Vec<f32>>,
        queue_counter: Arc<AtomicU32>,
        skip_flag: Arc<AtomicBool>,
        barrier: Arc<Barrier>,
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
                if !skip_flag.load(Relaxed) {
                    let _ = sp.write_to_buffer(data);
                } else {
                    sp.flush_queue();
                    barrier.wait();
                    barrier.wait();
                }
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

struct SampleProvider<T> {
    frames: Vec<T>,
    receiver: Receiver<Vec<T>>,
    queue_counter: Arc<AtomicU32>,
}

impl<T: Copy> SampleProvider<T> {
    fn flush_queue(&mut self) {
        loop {
            match self.receiver.try_recv() {
                Ok(_) => {
                    self.queue_counter.fetch_sub(1, Relaxed);
                }
                Err(_) => break,
            }
            self.frames.clear();
        }
    }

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
