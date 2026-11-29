//! Project notices from `Editor/Sources/EditorUI/Shell/Notifications.swift`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use cove_ui_compose::adaptive::{SurfaceEnvironment, SurfaceReader};
use cove_ui_compose::primitives::feedback::StatusTone;
use cove_ui_compose::primitives::overlays::toast::{
    NotificationHost, ToastAction, ToastController, ToastNotification, ToastPosition,
};
use cove_ui_compose::theme::{Theme, ThemeReader, ThemeViewExt};
use cove_ui_compose::{AnyView, Scope, View, ViewExt};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::state::editor_state::PlaybackState;

use crate::localization::localized;

thread_local! {
    static NOTICES: RefCell<BTreeMap<usize, Rc<EditorNotifications>>> = const { RefCell::new(BTreeMap::new()) };
}

pub struct EditorNotifications {
    center: Rc<ToastController>,
}

impl EditorNotifications {
    pub fn of(app: &EditorApplication) -> Rc<Self> {
        Self::for_window(app as *const EditorApplication as usize)
    }

    fn for_window(key: usize) -> Rc<Self> {
        NOTICES.with(|notices| {
            notices
                .borrow_mut()
                .entry(key)
                .or_insert_with(|| {
                    Rc::new(Self {
                        center: ToastController::new(3),
                    })
                })
                .clone()
        })
    }

    pub(crate) fn install_plugin_handler(app: &EditorApplication) {
        let key = app as *const EditorApplication as usize;
        app.set_plugin_notification_handler(Some(std::sync::Arc::new(move |text, is_error| {
            Self::for_window(key).post(
                text,
                "plugin-message",
                if is_error {
                    StatusTone::Danger
                } else {
                    StatusTone::Info
                },
                Some(5.0),
                "",
                None,
            );
        })));
    }

    pub fn release(app: &EditorApplication) {
        NOTICES.with(|notices| {
            notices
                .borrow_mut()
                .remove(&(app as *const EditorApplication as usize));
        });
    }

    pub fn post(
        &self,
        title: impl Into<String>,
        id: &str,
        tone: StatusTone,
        duration: Option<f64>,
        message: &str,
        action: Option<ToastAction>,
    ) {
        let mut notification = ToastNotification::new(title)
            .id(id)
            .tone(tone)
            .duration(duration)
            .message(message);
        notification.actions.extend(action);
        self.center.post(notification);
    }

    pub fn post_blocked_by_playback(&self, title: impl Into<String>, app: &Rc<EditorApplication>) {
        let app = Rc::downgrade(app);
        self.post(
            title,
            "playback-blocked",
            StatusTone::Warning,
            Some(5.0),
            "",
            Some(ToastAction::new(localized("Stop"), move || {
                if let Some(app) = app.upgrade() {
                    app.apply_playback_state(PlaybackState::Stopped);
                }
            })),
        );
    }
}

pub struct EditorNotificationHost(pub Rc<EditorNotifications>);

impl View for EditorNotificationHost {
    fn body(&self, _scope: &Scope) -> AnyView {
        let center = self.0.center.clone();
        AnyView::new(ThemeReader::new(move |theme: &Theme| {
            let center = center.clone();
            let mut opaque = theme.clone();
            opaque.colors.surface_floating = opaque.colors.surface_raised;
            SurfaceReader::new(move |surface: &cove_ui_compose::scene_core::Environment| {
                let mut below = surface.clone();
                below.safe_area.top += 32.0;
                NotificationHost::new(center.clone())
                    .width(340.0)
                    .position(ToastPosition::TopTrailing)
                    .composition_local(SurfaceEnvironment::key(), below)
                    .theme(opaque.clone())
            })
        }))
    }
}
