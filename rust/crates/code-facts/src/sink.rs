use crate::events::Event;

pub trait EventSink {
    fn emit(&mut self, event: Event);
}

#[derive(Clone, Debug, Default)]
pub struct EventBuffer {
    pub events: Vec<Event>,
}

impl EventBuffer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn bytes(&self) -> usize {
        self.events.len() * std::mem::size_of::<Event>()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

impl EventSink for EventBuffer {
    fn emit(&mut self, event: Event) {
        self.events.push(event);
    }
}
