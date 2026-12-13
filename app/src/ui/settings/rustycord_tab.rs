use super::mods::pressable;
use super::{ButtonKind, color, footer, mask_icon};
use crate::ui::Root;
use crate::updater::{self, Channel, State, Status};
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px, svg};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const RUSTYCORD_MARK: &str = "branding/rustycord/ui/rail_home.svg";
const BYTES_IN_MB: u64 = 1024 * 1024;
const TONE_GOOD: &str = "--text-feedback-positive";
const TONE_BAD: &str = "--text-feedback-critical";
const TONE_QUIET: &str = "--text-subtle";

struct MemoryUse {
    now: u64,
    peak: u64,
}

#[cfg(windows)]
fn memory_use() -> Option<MemoryUse> {
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;

    let mut extended = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    let read = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut extended).cast::<PROCESS_MEMORY_COUNTERS>(),
            extended.cb,
        )
    };
    if read.is_ok() {
        return Some(MemoryUse {
            now: extended.PrivateWorkingSetSize as u64,
            peak: extended.PeakWorkingSetSize as u64,
        });
    }

    let mut basic = PROCESS_MEMORY_COUNTERS {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    let size = basic.cb;
    let read = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut basic, size) };
    read.is_ok().then(|| MemoryUse {
        now: basic.WorkingSetSize as u64,
        peak: basic.PeakWorkingSetSize as u64,
    })
}

#[cfg(not(windows))]
fn memory_use() -> Option<MemoryUse> {
    None
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn megabytes(bytes: u64, ru: bool) -> String {
    let amount = bytes / BYTES_IN_MB;
    if ru {
        format!("{amount} МБ")
    } else {
        format!("{amount} MB")
    }
}

fn running_time(running: Duration, ru: bool) -> String {
    let total_minutes = running.as_secs() / 60;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    match (hours, ru) {
        (0, true) => format!("{minutes} мин"),
        (0, false) => format!("{minutes} min"),
        (_, true) => format!("{hours} ч {minutes} мин"),
        (_, false) => format!("{hours} h {minutes} min"),
    }
}

fn started_at(running: Duration, ru: bool) -> String {
    let now = chrono::Local::now();
    let started = now - chrono::TimeDelta::seconds(running.as_secs() as i64);
    let time = started.format("%H:%M");
    let today = started.date_naive() == now.date_naive();
    match (today, ru) {
        (true, true) => format!("Запущен сегодня в {time}"),
        (true, false) => format!("Started today at {time}"),
        (false, true) => format!("Запущен {} в {time}", started.format("%d.%m")),
        (false, false) => format!("Started {} at {time}", started.format("%b %-d")),
    }
}

fn checked_ago(checked: u64, now: u64, ru: bool) -> String {
    let minutes = now.saturating_sub(checked) / 60;
    match minutes {
        0 if ru => "Проверено только что.".to_owned(),
        0 => "Last checked just now.".to_owned(),
        1..60 if ru => format!("Проверено {minutes} мин назад."),
        1 => "Last checked 1 minute ago.".to_owned(),
        2..60 => format!("Last checked {minutes} minutes ago."),
        _ => {
            use chrono::TimeZone as _;
            let time = chrono::Local
                .timestamp_opt(checked as i64, 0)
                .single()
                .map(|time| time.format("%H:%M").to_string())
                .unwrap_or_default();
            if ru {
                format!("Последняя проверка в {time}.")
            } else {
                format!("Last checked at {time}.")
            }
        }
    }
}

fn update_line(state: &State, status: &Status, now: u64, ru: bool) -> (String, &'static str) {
    let said = |russian: &str, english: &str| if ru { russian.to_owned() } else { english.to_owned() };
    match state {
        State::Ready { version } => (
            if ru {
                format!("Версия {version} загружена. Перезапустите, чтобы установить.")
            } else {
                format!("Version {version} is ready. Restart to install it.")
            },
            TONE_GOOD,
        ),
        State::Downloading { version } => (
            if ru {
                format!("Загружается версия {version}.")
            } else {
                format!("Downloading version {version}.")
            },
            TONE_QUIET,
        ),
        State::NotAvailable if status.checking => (
            said("Идёт проверка обновлений.", "Checking for updates."),
            TONE_QUIET,
        ),
        State::NotAvailable if status.not_installed => (
            said(
                "Обновляется только установленная версия.",
                "Updates need the installed app.",
            ),
            TONE_QUIET,
        ),
        State::NotAvailable => match (&status.error, status.last_checked) {
            (Some(error), _) => (
                if ru {
                    format!("Последняя проверка не удалась: {error}.")
                } else {
                    format!("The last check failed: {error}.")
                },
                TONE_BAD,
            ),
            (None, Some(checked)) => (
                if ru {
                    format!("Обновлений нет. {}", checked_ago(checked, now, true))
                } else {
                    format!("Up to date. {}", checked_ago(checked, now, false))
                },
                TONE_GOOD,
            ),
            (None, None) => (
                said(
                    "Обновления проверяются автоматически.",
                    "Updates are checked automatically.",
                ),
                TONE_QUIET,
            ),
        },
    }
}

fn version_line(ru: bool) -> String {
    let version = updater::current_version();
    let build = crate::provenance::short();
    let channel = match updater::channel() {
        Channel::Stable => "Stable",
        Channel::Nightly => "Nightly",
    };
    if ru {
        format!("Версия {version}, канал {channel}, сборка {build}")
    } else {
        format!("Version {version}, {channel} channel, build {build}")
    }
}

fn plugins_note(enabled: usize, total: usize, master: bool, ru: bool) -> String {
    let off = total.saturating_sub(enabled);
    match (master, ru) {
        (false, true) => "Все плагины выключены".to_owned(),
        (false, false) => "All plugins are switched off".to_owned(),
        (true, true) => format!("Выключено: {off}"),
        (true, false) => format!("Off: {off}"),
    }
}

fn figure_value(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(28.))
        .line_height(px(32.))
        .font_weight(FontWeight(600.))
        .text_color(color("--text-strong"))
        .child(text.into())
}

fn figure(title: &'static str, value: AnyElement, note: String, first: bool) -> AnyElement {
    div()
        .flex_1()
        .min_w(px(0.))
        .pt(px(16.))
        .px(px(20.))
        .pb(px(18.))
        .when(!first, |this| {
            this.border_l_1().border_color(color("--border-subtle"))
        })
        .flex()
        .flex_col()
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(18.))
                .text_color(color("--text-subtle"))
                .child(title),
        )
        .child(div().mt(px(6.)).child(value))
        .child(
            div()
                .mt(px(4.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(color("--text-muted"))
                .child(SharedString::from(note)),
        )
        .into_any_element()
}

fn figures(enabled: usize, total: usize, master: bool, ru: bool) -> AnyElement {
    let mut cells: Vec<(&'static str, AnyElement, String)> = Vec::new();
    if let Some(memory) = memory_use() {
        cells.push((
            if ru { "Память сейчас" } else { "Memory now" },
            figure_value(megabytes(memory.now, ru)).into_any_element(),
            if ru {
                format!("Пик за сессию: {}", megabytes(memory.peak, true))
            } else {
                format!("Peak this session: {}", megabytes(memory.peak, false))
            },
        ));
    }
    let plugins_on = div()
        .flex()
        .items_baseline()
        .gap(px(6.))
        .child(figure_value(enabled.to_string()))
        .child(
            div()
                .text_size(px(16.))
                .line_height(px(20.))
                .font_weight(FontWeight(500.))
                .text_color(color("--text-subtle"))
                .child(SharedString::from(if ru {
                    format!("из {total}")
                } else {
                    format!("of {total}")
                })),
        )
        .into_any_element();
    cells.push((
        if ru { "Включено плагинов" } else { "Plugins on" },
        plugins_on,
        plugins_note(enabled, total, master, ru),
    ));
    let running = Duration::from_millis(crate::start_trace::now_ms());
    cells.push((
        if ru { "Работает" } else { "Running for" },
        figure_value(running_time(running, ru)).into_any_element(),
        started_at(running, ru),
    ));
    div()
        .mt(px(28.))
        .flex()
        .bg(color("--background-surface-high"))
        .border_1()
        .border_color(color("--border-subtle"))
        .rounded(px(12.))
        .children(
            cells
                .into_iter()
                .enumerate()
                .map(|(index, (title, value, note))| figure(title, value, note, index == 0)),
        )
        .into_any_element()
}

fn shortcut(id: &'static str, icon: &'static str, text: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_1()
        .min_w(px(0.))
        .h(px(44.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(8.))
        .bg(color("--control-secondary-background-default"))
        .hover(|style| style.bg(color("--control-secondary-background-hover")))
        .active(|style| style.bg(color("--control-secondary-background-active")))
        .cursor_pointer()
        .child(mask_icon(icon, 20., "--text-subtle"))
        .child(
            div()
                .min_w(px(0.))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .text_size(px(14.))
                .line_height(px(18.))
                .font_weight(FontWeight(500.))
                .text_color(color("--text-strong"))
                .child(text),
        )
}

impl Root {
    pub(super) fn rustycord_overview(
        &self,
        enabled: usize,
        total: usize,
        master: bool,
        ru: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        vec![
            self.rustycord_about(ru, cx),
            figures(enabled, total, master, ru),
            self.rustycord_shortcuts(ru, cx),
        ]
    }

    fn rustycord_about(&self, ru: bool, cx: &mut Context<Self>) -> AnyElement {
        let status = updater::status();
        let (status_text, status_tone) = update_line(&updater::state(), &status, unix_now(), ru);
        let mark = div()
            .flex_none()
            .size(px(72.))
            .rounded(px(18.))
            .bg(color("--background-brand"))
            .flex()
            .items_center()
            .justify_center()
            .child(
                svg()
                    .path(RUSTYCORD_MARK)
                    .size(px(60.))
                    .flex_none()
                    .text_color(gpui::white()),
            );
        let update_status = div()
            .mt(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(14.))
            .line_height(px(18.))
            .text_color(color(status_tone))
            .child(
                div()
                    .flex_none()
                    .size(px(8.))
                    .rounded_full()
                    .bg(color(status_tone)),
            )
            .child(div().min_w(px(0.)).child(SharedString::from(status_text)));
        let name = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(px(24.))
                    .line_height(px(32.))
                    .font_weight(FontWeight(600.))
                    .text_color(color("--text-strong"))
                    .child("Rustycord"),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(18.))
                    .text_color(color("--text-subtle"))
                    .child(SharedString::from(version_line(ru))),
            )
            .child(update_status);
        let actions = div()
            .flex_none()
            .flex()
            .gap(px(8.))
            .child(
                pressable(
                    "rustycord-source",
                    if ru { "Исходный код" } else { "Source Code" },
                    ButtonKind::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings_open_url(footer::RUSTYCORD_URL, cx)
                })),
            )
            .child(
                pressable(
                    "rustycord-check-updates",
                    if ru {
                        "Проверить обновления"
                    } else {
                        "Check for Updates"
                    },
                    ButtonKind::Primary,
                )
                .when(status.checking, |this| this.opacity(0.5))
                .on_click(cx.listener(|_, _, _, cx| {
                    updater::request_check();
                    cx.notify();
                })),
            );
        div()
            .flex()
            .items_center()
            .gap(px(20.))
            .child(mark)
            .child(name)
            .child(actions)
            .into_any_element()
    }

    fn rustycord_shortcuts(&self, ru: bool, cx: &mut Context<Self>) -> AnyElement {
        div()
            .mt(px(12.))
            .flex()
            .gap(px(8.))
            .child(
                shortcut(
                    "rustycord-data-folder",
                    "plugin_folder",
                    if ru { "Папка данных" } else { "Data Folder" },
                )
                .on_click(|_, _, _| {
                    if let Some(dir) = crate::storage::data_dir() {
                        super::themes::open_folder(&dir);
                    }
                }),
            )
            .child(
                shortcut(
                    "rustycord-themes-folder",
                    "theme_palette",
                    if ru { "Папка тем" } else { "Themes Folder" },
                )
                .on_click(|_, _, _| super::themes::open_themes_folder()),
            )
            .child(
                shortcut(
                    "rustycord-report-bug",
                    "settings_report_bug",
                    if ru { "Сообщить о баге" } else { "Report a Bug" },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings_nav_clicked(super::Page::ReportBug, "report_bug");
                    cx.notify();
                })),
            )
            .child(
                shortcut(
                    "rustycord-restart",
                    "system_refresh",
                    if ru { "Перезапустить" } else { "Restart" },
                )
                .on_click(cx.listener(move |this, _, _, cx| this.rustycord_restart(ru, cx))),
            )
            .into_any_element()
    }

    fn rustycord_restart(&mut self, ru: bool, cx: &mut Context<Self>) {
        if matches!(updater::state(), State::Ready { .. }) {
            self.update_clicked(cx);
            return;
        }
        match crate::relaunch::start_successor() {
            Ok(()) => cx.quit(),
            Err(error) => {
                tracing::warn!(%error, "restart: could not start a new copy");
                let message = if ru {
                    "Не удалось перезапустить Rustycord."
                } else {
                    "Rustycord could not be restarted."
                };
                self.put_app_toast(message.to_owned(), false, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    #[test]
    fn memory_is_shown_in_whole_megabytes() {
        assert_eq!(megabytes(92 * BYTES_IN_MB + 700_000, false), "92 MB");
        assert_eq!(megabytes(92 * BYTES_IN_MB, true), "92 МБ");
        assert_eq!(megabytes(0, false), "0 MB");
    }

    #[test]
    fn running_time_drops_the_hours_until_the_first_one() {
        assert_eq!(running_time(Duration::from_secs(59), false), "0 min");
        assert_eq!(running_time(Duration::from_secs(12 * 60), true), "12 мин");
        assert_eq!(
            running_time(Duration::from_secs(3 * 3600 + 12 * 60 + 40), true),
            "3 ч 12 мин"
        );
        assert_eq!(
            running_time(Duration::from_secs(3600), false),
            "1 h 0 min"
        );
    }

    #[test]
    fn a_recent_check_is_told_in_minutes() {
        assert_eq!(checked_ago(NOW - 30, NOW, false), "Last checked just now.");
        assert_eq!(checked_ago(NOW - 30, NOW, true), "Проверено только что.");
        assert_eq!(checked_ago(NOW - 60, NOW, false), "Last checked 1 minute ago.");
        assert_eq!(checked_ago(NOW - 300, NOW, false), "Last checked 5 minutes ago.");
        assert_eq!(checked_ago(NOW - 300, NOW, true), "Проверено 5 мин назад.");
        assert!(checked_ago(NOW - 3600, NOW, false).starts_with("Last checked at "));
        assert_eq!(checked_ago(NOW + 90, NOW, false), "Last checked just now.");
    }

    #[test]
    fn the_update_line_follows_the_updater() {
        let quiet = Status::default();
        let ready = State::Ready {
            version: "0.6.5".to_owned(),
        };
        let (text, tone) = update_line(&ready, &quiet, NOW, false);
        assert_eq!(text, "Version 0.6.5 is ready. Restart to install it.");
        assert_eq!(tone, TONE_GOOD);

        let checking = Status {
            checking: true,
            ..Status::default()
        };
        assert_eq!(
            update_line(&State::NotAvailable, &checking, NOW, true),
            ("Идёт проверка обновлений.".to_owned(), TONE_QUIET)
        );

        let portable = Status {
            not_installed: true,
            ..Status::default()
        };
        assert_eq!(
            update_line(&State::NotAvailable, &portable, NOW, false),
            ("Updates need the installed app.".to_owned(), TONE_QUIET)
        );

        let failed = Status {
            error: Some("no network".to_owned()),
            last_checked: Some(NOW - 60),
            ..Status::default()
        };
        assert_eq!(
            update_line(&State::NotAvailable, &failed, NOW, false),
            ("The last check failed: no network.".to_owned(), TONE_BAD)
        );

        let checked = Status {
            last_checked: Some(NOW - 300),
            ..Status::default()
        };
        assert_eq!(
            update_line(&State::NotAvailable, &checked, NOW, true),
            (
                "Обновлений нет. Проверено 5 мин назад.".to_owned(),
                TONE_GOOD
            )
        );

        assert_eq!(
            update_line(&State::NotAvailable, &quiet, NOW, false),
            ("Updates are checked automatically.".to_owned(), TONE_QUIET)
        );
    }

    #[test]
    fn the_plugins_note_counts_what_is_off() {
        assert_eq!(plugins_note(18, 329, true, false), "Off: 311");
        assert_eq!(plugins_note(1, 2, true, true), "Выключено: 1");
        assert_eq!(plugins_note(18, 329, false, true), "Все плагины выключены");
        assert_eq!(plugins_note(5, 3, true, false), "Off: 0");
    }
}
