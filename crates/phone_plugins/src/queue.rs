//! One thread that changes files for plugins, in the order in which they asked.

use std::{
    collections::VecDeque,
    io,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

use plugin_vault::DueSave;

enum Job {
    Work(Box<dyn FnOnce() + Send>),
    Save(DueSave),
}

pub(crate) struct Queue(Sender<Job>);

impl Queue {
    pub(crate) fn new() -> io::Result<Self> {
        let (sender, jobs) = mpsc::channel();
        thread::Builder::new()
            .name("plugin files".to_owned())
            .spawn(move || run(&jobs))?;
        Ok(Self(sender))
    }

    pub(crate) fn add(&self, work: impl FnOnce() + Send + 'static) {
        self.send(Job::Work(Box::new(work)));
    }

    pub(crate) fn save_later(&self, save: DueSave) {
        self.send(Job::Save(save));
    }

    /// Waits until everything that came before is done. `false` when that takes too long.
    pub(crate) fn finish(&self, patience: Duration) -> bool {
        let (done, is_done) = mpsc::channel();
        self.add(move || {
            done.send(()).ok();
        });
        is_done.recv_timeout(patience).is_ok()
    }

    fn send(&self, job: Job) {
        if self.0.send(job).is_err() {
            log::error!("the thread for the files of plugins has ended");
        }
    }
}

/// Ends with the last sender. What is still to be saved by then is saved at once.
fn run(jobs: &Receiver<Job>) {
    let mut saves: VecDeque<(Instant, DueSave)> = VecDeque::new();
    loop {
        let now = Instant::now();
        while let Some((_, save)) = saves.pop_front_if(|(due, _)| *due <= now) {
            save.save();
        }
        let job = match saves.front() {
            Some((due, _)) => jobs.recv_timeout(due.saturating_duration_since(now)),
            None => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match job {
            Ok(Job::Work(work)) => work(),
            Ok(Job::Save(save)) => saves.push_back((Instant::now() + DueSave::DELAY, save)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    for (_, save) in saves {
        save.save();
    }
}
