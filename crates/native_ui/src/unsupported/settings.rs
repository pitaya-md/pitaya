use async_channel::Sender;

use crate::Settings;

pub(crate) struct Observer;

pub(crate) fn settings() -> Settings {
    Settings::default()
}

pub(crate) fn observe(_: Sender<()>) -> Observer {
    Observer
}
