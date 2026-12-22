use crate::{Adapter, Ending, Event, Report, Result, Usage};
use std::marker::PhantomData;

#[derive(Default)]
pub struct State;

impl State {
    pub fn session(&mut self, _id: &str) -> Result<()> {
        Ok(())
    }

    pub fn turn(&mut self) {}

    pub fn start(&mut self, _id: &str) -> Result<()> {
        Ok(())
    }

    #[must_use]
    pub fn has_started(&self, _id: &str) -> bool {
        false
    }

    pub fn finish(&mut self, _id: &str) -> Result<()> {
        Ok(())
    }

    pub fn end(&mut self, _error: Option<&str>, _usage: Option<Usage>) {}
}

pub struct Transcript<'a>(PhantomData<&'a dyn Adapter>);

impl<'a> Transcript<'a> {
    #[must_use]
    pub fn new(_adapter: &'a dyn Adapter, _resumed: Option<&str>) -> Self {
        Self(PhantomData)
    }

    pub fn push(&mut self, _bytes: &[u8]) -> Result<Vec<Event>> {
        Ok(Vec::new())
    }

    pub fn stop(&mut self) {}

    #[must_use]
    pub fn finish(self, _exit: Option<i32>, _whole: bool) -> Report {
        Report {
            ending: Ending::Incomplete,
            session: None,
            usage: None,
        }
    }
}
