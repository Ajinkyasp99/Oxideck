//! The tray icon and its menu.

use crate::protocol::DeviceKind;
use ksni::MenuItem;
use ksni::menu::StandardItem;
use tokio::sync::mpsc;

/// What the user picked in the menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// With the page to show.
    OpenWindow(&'static str),
    Show(DeviceKind),
    DisconnectViewers,
    Quit,
}

pub struct HubTray {
    pub connected: usize,
    /// Whether a device is watching the screen.
    pub watched: bool,
    pub has_phone: bool,
    pub has_tablet: bool,
    pub actions: mpsc::UnboundedSender<Action>,
}

impl HubTray {
    fn pick(&self, action: Action) {
        // Fails only while the hub is already stopping.
        let _ = self.actions.send(action);
    }
}

impl ksni::Tray for HubTray {
    fn id(&self) -> String {
        "oxideck-hub".into()
    }

    fn title(&self) -> String {
        "OxiDeck".into()
    }

    fn icon_name(&self) -> String {
        let name = if self.watched {
            "view-reveal-symbolic"
        } else {
            "dev.oxideck.Hub-symbolic"
        };
        name.into()
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let devices = match self.connected {
            0 => "no devices connected".into(),
            1 => "1 device connected".into(),
            n => format!("{n} devices connected"),
        };
        let entry = |label: &str, visible, action| -> MenuItem<Self> {
            StandardItem {
                label: label.into(),
                visible,
                activate: Box::new(move |tray: &mut Self, _| tray.pick(action)),
                ..Default::default()
            }
            .into()
        };
        vec![
            StandardItem {
                label: format!("Status: running, {devices}"),
                enabled: false,
                ..Default::default()
            }
            .into(),
            entry("Open OxiDeck", true, Action::OpenWindow("devices")),
            entry(
                "Show phone",
                self.has_phone,
                Action::Show(DeviceKind::Phone),
            ),
            entry(
                "Show tablet",
                self.has_tablet,
                Action::Show(DeviceKind::Tablet),
            ),
            entry("Open shelf", true, Action::OpenWindow("shelf")),
            entry("Pair device", true, Action::OpenWindow("pair")),
            entry(
                "Stop screen viewing",
                self.watched,
                Action::DisconnectViewers,
            ),
            MenuItem::Separator,
            entry("Quit", true, Action::Quit),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksni::Tray;

    fn items(tray: &HubTray) -> Vec<StandardItem<HubTray>> {
        tray.menu()
            .into_iter()
            .filter_map(|item| match item {
                MenuItem::Standard(item) if item.visible => Some(item),
                _ => None,
            })
            .collect()
    }

    fn tray(connected: usize) -> (HubTray, mpsc::UnboundedReceiver<Action>) {
        let (actions, picked) = mpsc::unbounded_channel();
        let tray = HubTray {
            connected,
            watched: false,
            has_phone: false,
            has_tablet: false,
            actions,
        };
        (tray, picked)
    }

    #[test]
    fn devices_can_only_be_shown_after_pairing() {
        let (tray, _rx) = tray(0);

        let labels: Vec<_> = items(&tray).into_iter().map(|i| i.label).collect();

        assert_eq!(
            labels,
            [
                "Status: running, no devices connected",
                "Open OxiDeck",
                "Open shelf",
                "Pair device",
                "Quit"
            ]
        );
    }

    #[test]
    fn status_line_counts_devices() {
        for (count, text) in [
            (1, "Status: running, 1 device connected"),
            (2, "Status: running, 2 devices connected"),
        ] {
            assert_eq!(items(&tray(count).0)[0].label, text);
        }
    }

    #[test]
    fn viewing_can_be_stopped_while_a_device_watches() {
        let (mut tray, mut picked) = tray(1);
        tray.watched = true;

        let item = items(&tray).swap_remove(4);
        assert_eq!(item.label, "Stop screen viewing");
        (item.activate)(&mut tray, None);

        assert_eq!(picked.try_recv(), Ok(Action::DisconnectViewers));
    }

    #[test]
    fn menu_items_report_what_was_picked() {
        for (position, action) in [
            (1, Action::OpenWindow("devices")),
            (2, Action::Show(DeviceKind::Phone)),
            (3, Action::Show(DeviceKind::Tablet)),
            (4, Action::OpenWindow("shelf")),
            (5, Action::OpenWindow("pair")),
            (6, Action::Quit),
        ] {
            let (mut tray, mut picked) = tray(0);
            (tray.has_phone, tray.has_tablet) = (true, true);

            let item = items(&tray).swap_remove(position);
            (item.activate)(&mut tray, None);

            assert_eq!(picked.try_recv(), Ok(action));
        }
    }
}
