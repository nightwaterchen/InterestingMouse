//! Native WinRT subscriptions wake the service immediately on track, playback and timeline changes.
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};
use windows::{core::Result, Foundation::TypedEventHandler, Media::Control::*};
pub struct SessionEvents {
    session: GlobalSystemMediaTransportControlsSession,
    timeline: Option<i64>,
    playback: Option<i64>,
    media: Option<i64>,
}
impl SessionEvents {
    pub fn observe(
        session: &GlobalSystemMediaTransportControlsSession,
        signal: &Arc<AtomicU32>,
    ) -> Self {
        let s = signal.clone();
        let timeline = session
            .TimelinePropertiesChanged(&TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                TimelinePropertiesChangedEventArgs,
            >::new(move |_, _| {
                s.fetch_or(2, Ordering::Release);
                Ok(())
            }))
            .ok();
        let s = signal.clone();
        let playback = session
            .PlaybackInfoChanged(&TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                PlaybackInfoChangedEventArgs,
            >::new(move |_, _| {
                s.fetch_or(2, Ordering::Release);
                Ok(())
            }))
            .ok();
        let s = signal.clone();
        let media = session
            .MediaPropertiesChanged(&TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                MediaPropertiesChangedEventArgs,
            >::new(move |_, _| {
                s.fetch_or(1, Ordering::Release);
                Ok(())
            }))
            .ok();
        Self {
            session: session.clone(),
            timeline,
            playback,
            media,
        }
    }
    pub fn same(&self, session: &GlobalSystemMediaTransportControlsSession) -> bool {
        self.session == *session
    }
}
impl Drop for SessionEvents {
    fn drop(&mut self) {
        if let Some(t) = self.timeline {
            let _ = self.session.RemoveTimelinePropertiesChanged(t);
        }
        if let Some(t) = self.playback {
            let _ = self.session.RemovePlaybackInfoChanged(t);
        }
        if let Some(t) = self.media {
            let _ = self.session.RemoveMediaPropertiesChanged(t);
        }
    }
}
pub struct ManagerEvents {
    pub manager: GlobalSystemMediaTransportControlsSessionManager,
    sessions: Option<i64>,
    current: Option<i64>,
}
impl ManagerEvents {
    pub fn new(signal: &Arc<AtomicU32>) -> Result<Self> {
        let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?;
        let s = signal.clone();
        let sessions = manager
            .SessionsChanged(&TypedEventHandler::<
                GlobalSystemMediaTransportControlsSessionManager,
                SessionsChangedEventArgs,
            >::new(move |_, _| {
                s.fetch_or(2, Ordering::Release);
                Ok(())
            }))
            .ok();
        let s = signal.clone();
        let current = manager
            .CurrentSessionChanged(&TypedEventHandler::<
                GlobalSystemMediaTransportControlsSessionManager,
                CurrentSessionChangedEventArgs,
            >::new(move |_, _| {
                s.fetch_or(2, Ordering::Release);
                Ok(())
            }))
            .ok();
        Ok(Self {
            manager,
            sessions,
            current,
        })
    }
}
impl Drop for ManagerEvents {
    fn drop(&mut self) {
        if let Some(t) = self.sessions {
            let _ = self.manager.RemoveSessionsChanged(t);
        }
        if let Some(t) = self.current {
            let _ = self.manager.RemoveCurrentSessionChanged(t);
        }
    }
}
