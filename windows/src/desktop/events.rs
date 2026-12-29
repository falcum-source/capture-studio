//! An independent, read-only view of the existing audience board. No extra
//! network connections or polling quota. Animate visible chat on the editor clock.
use super::*;
use capture_studio::{
    audience::{
        chat::{ChatRenderer, ChatStyle, Motion, ENTRY_DURATION},
        LineRef, Snapshot, ORIGINS, ROWS,
    },
    draw::{rect, BASE, BORDER, CARD, MUTED, WHITE},
};
use std::cell::Cell;

thread_local! {
    static CHAT: Popout = Popout::default();
    static EVENTS: Popout = Popout::default();
}
#[derive(Default)]
struct Popout {
    handle: Cell<HWND>,
    data: RefCell<Data>,
}
#[derive(Default)]
struct Data {
    page: Snapshot,
    chat: ChatStyle,
    renderer: ChatRenderer,
    start: Option<std::time::Instant>,
    arriving: Option<std::time::Instant>,
    trailing: Vec<LineRef>,
    simulated: bool,
    style: capture_studio::studio::Appearance,
    offset: usize,
    hide: Option<bool>,
    link: Option<Tab>,
}
fn popout(feed: Feed) -> &'static std::thread::LocalKey<Popout> {
    match feed {
        Feed::Chat => &CHAT,
        Feed::Alerts => &EVENTS,
    }
}
pub(super) unsafe fn animated_chat() -> Option<HWND> {
    CHAT.with(|p| {
        let h = p.handle.get();
        if h.is_invalid() || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return None;
        }
        let data = p.data.try_borrow().ok()?;
        (data.arriving.is_some() || data.page.lines.iter().any(|l| data.chat.animated_name(l)))
            .then_some(h)
    })
}

pub(super) unsafe fn clear_samples() {
    for feed in [Feed::Chat, Feed::Alerts] {
        popout(feed).with(|window| {
            let h = window.handle.get();
            let mut data = window.data.borrow_mut();
            if !h.is_invalid() && data.simulated {
                data.simulated = false;
                data.offset = 0;
                data.page = Snapshot::default();
                data.arriving = None;
                data.trailing.clear();
                drop(data);
                let _ = InvalidateRect(h, None, false);
                let _ = UpdateWindow(h);
            }
        });
    }
}
pub(super) unsafe fn close() {
    for feed in [Feed::Chat, Feed::Alerts] {
        let h = popout(feed).with(|window| window.handle.get());
        if !h.is_invalid() {
            let _ = DestroyWindow(h);
        }
    }
}
pub(super) unsafe fn show(feed: Feed) {
    let old = popout(feed).with(|window| window.handle.get());
    if !old.is_invalid() {
        let _ = ShowWindow(old, SW_RESTORE);
        let _ = SetForegroundWindow(old);
        return;
    }
    let Ok(module) = GetModuleHandleW(None) else {
        return;
    };
    let instance = HINSTANCE(module.0);
    let class = w!("app.capturestudio.events");
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance,
        lpszClassName: class,
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        ..Default::default()
    });
    if let Ok(h) = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        class,
        match feed {
            Feed::Chat => w!("Chat · Capture Studio"),
            Feed::Alerts => w!("Stream events · Capture Studio"),
        },
        WS_OVERLAPPEDWINDOW,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        540,
        530,
        None,
        None,
        instance,
        None,
    ) {
        popout(feed).with(|window| window.handle.set(h));
        for (attr, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, 1i32),
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0),
        ] {
            let _ = DwmSetWindowAttribute(h, attr, (&value as *const i32).cast(), 4);
        }
        // This only samples the local board. Frame timing stays on the editor clock.
        SetTimer(h, 1, if feed == Feed::Chat { 50 } else { 1000 }, None);
        let _ = PostMessageW(h, WM_TIMER, WPARAM(1), LPARAM(0));
        let _ = ShowWindow(h, SW_SHOW);
    }
}
unsafe fn refresh(h: HWND, feed: Feed, data: &mut Data, delta: i32) {
    with_window(|window| {
        let hide = window.ui.doc.hide_on_primary
            && MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST)
                == MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let link = (window.ui.page == Page::Studio && feed == Feed::Chat).then_some(
            if window.ui.live.is_some() {
                Tab::Chat
            } else {
                Tab::Accounts
            },
        );
        if feed == Feed::Chat && data.chat != window.ui.doc.audience.chat_style {
            data.chat = window.ui.doc.audience.chat_style.clone();
            let _ = InvalidateRect(h, None, false);
        }
        if data.style != window.ui.doc.appearance || data.link != link {
            data.style = window.ui.doc.appearance;
            data.link = link;
            let _ = InvalidateRect(h, None, false);
        }
        if data.hide != Some(hide)
            && SetWindowDisplayAffinity(
                h,
                if hide {
                    WDA_EXCLUDEFROMCAPTURE
                } else {
                    WDA_NONE
                },
            )
            .is_ok()
        {
            data.hide = Some(hide);
            let _ = InvalidateRect(h, None, false);
        }
        let simulation = window.ui.simulation.as_ref().filter(|s| match feed {
            Feed::Chat => s.has_chat(),
            Feed::Alerts => s.has_alerts(),
        });
        if data.simulated != simulation.is_some() {
            data.simulated = simulation.is_some();
            data.offset = 0;
            data.page = Snapshot::default();
            data.arriving = None;
            data.trailing.clear();
            let _ = InvalidateRect(h, None, false);
        }
        let mut show = |board: &capture_studio::audience::Board| {
            let next = data.offset.saturating_add_signed(delta as isize);
            let alerts = feed == Feed::Alerts;
            let count = if alerts {
                board.alerts.len()
            } else {
                board.chat.len()
            };
            if next < count {
                data.offset = next;
            }
            if data.offset >= count {
                data.offset = 0;
            }
            let page = board.page(alerts, data.offset);
            if page != data.page {
                // Scroll live arrivals only. Opening the window, navigating
                // history and moderation should show the new page immediately.
                if !alerts && (page.lines.first() != data.page.lines.first() || delta != 0) {
                    let fresh = data.chat.animate
                        && delta == 0
                        && data.offset == 0
                        && data
                            .page
                            .lines
                            .first()
                            .is_some_and(|old| page.lines.contains(old));
                    data.arriving = fresh.then(std::time::Instant::now);
                }
                data.page = page;
                let _ = InvalidateRect(h, None, false);
            }
            data.trailing.clear();
            if data.arriving.is_some() {
                data.trailing
                    .extend(board.chat.iter().rev().skip(ROWS).take(ROWS).cloned());
            }
        };
        if let Some(sim) = simulation {
            show(&sim.board);
        } else if let Ok(board) = window.ui.audience.board.try_lock() {
            show(&board);
        }
    });
}

unsafe fn scale(h: HWND, data: &Data, bounds: RECT) -> f32 {
    (GetDpiForWindow(h) as f32 / 96. * data.style.scale as f32 / 100.)
        .min(bounds.right as f32 / 400.)
        .min(bounds.bottom as f32 / 374.)
}

fn link_area(bounds: capture_studio::draw::Rect) -> capture_studio::draw::Rect {
    rect(bounds.r() - 112., bounds.b() - 46., 96., 32.)
}
unsafe fn paint(h: HWND, dc: HDC, feed: Feed, data: &mut Data) {
    let mut bounds = RECT::default();
    if GetClientRect(h, &mut bounds).is_err() {
        return;
    }
    let (w, t) = (bounds.right, bounds.bottom);
    if w < 1 || t < 1 {
        return;
    }
    let scale = scale(h, data, bounds);
    let mut c = Canvas::new(w as u32, t as u32, scale);
    c.style = data.style;
    c.style.darkness = 0;
    c.clear(BASE);
    let b = c.bounds();
    let page = &data.page;
    let chat = feed == Feed::Chat;
    c.text(
        18.,
        26.,
        if chat { "Chat" } else { "Stream events" },
        18.,
        true,
        WHITE,
    );
    if let Some(tab) = data.link {
        let area = link_area(b);
        c.round(area, ACCENT, 5.);
        c.centre(
            area,
            if tab == Tab::Accounts {
                "Accounts"
            } else {
                "Audience"
            },
            13.,
            true,
            BASE,
        );
    }
    let label = if data.simulated {
        "Simulation".into()
    } else {
        page.viewers()
            .map_or_else(|| "All channels".into(), |n| format!("{n} watching"))
    };
    c.right(b.w - 18., 26., &label, 13., true, ACCENT);
    c.fill(rect(0., 51., b.w, 1.), BORDER);
    let statuses = page
        .subscriber_status
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.is_empty())
        .map(|(i, s)| format!("YouTube subs {} · {s}", i + 1))
        .collect::<Vec<_>>()
        .join("     ");
    let extra = if statuses.is_empty() { 0. } else { 23. };
    if extra > 0. {
        c.fit_text(rect(17., 55., b.w - 34., 20.), &statuses, 12., false, MUTED);
    }
    let height = (b.h - 110. - extra) / ROWS as f32;
    if page.lines.is_empty() {
        c.centre(
            rect(0., b.cy() - 36., b.w, 34.),
            if chat {
                "No messages yet"
            } else {
                "No events yet"
            },
            17.,
            true,
            WHITE,
        );
        c.centre(
            rect(0., b.cy(), b.w, 26.),
            if data.link == Some(Tab::Accounts) {
                "Open Accounts or TikFinity to connect chat."
            } else {
                "Manage channels under Tools  ›  Chat and events."
            },
            13.,
            false,
            MUTED,
        );
    }
    if chat && !page.lines.is_empty() {
        // Keep the private history scrollable, including filtered messages.
        let now = std::time::Instant::now();
        let elapsed = now.duration_since(*data.start.get_or_insert(now));
        let age = data
            .arriving
            .map_or(ENTRY_DURATION, |start| now.duration_since(start));
        let motion = Motion::at(&data.chat, &page.lines, elapsed, age);
        if !motion.entering() {
            data.arriving = None;
        }
        let bitmap = data
            .renderer
            .paint_with_tail(&data.chat, &page.lines, &data.trailing, motion);
        let width = (b.w - 26.)
            .min((height * ROWS as f32) * bitmap.width() as f32 / bitmap.height() as f32);
        let h = width * bitmap.height() as f32 / bitmap.width() as f32;
        c.image(&bitmap, rect(13., b.b() - 56. - h, width, h));
    }
    for (i, line) in page.lines.iter().filter(|_| !chat).enumerate() {
        let y = 57. + extra + height * i as f32;
        c.fill(rect(3., y, b.w - 6., height - 1.), CARD);
        c.text(
            20.,
            y + height * 0.45,
            ORIGINS[line.source],
            12.,
            true,
            match line.source {
                0 => 0xc6a7ff,
                capture_studio::audience::TIKTOK_CHAT => 0x55e6e1,
                _ => 0xff9696,
            },
        );
        let title = format!("{} {}", line.name, line.alert);
        let text_y = if line.text.is_empty() {
            height / 2.
        } else {
            height * 0.31
        };
        c.fit_text(
            rect(100., y + text_y - 12., b.w - 126., 24.),
            &title,
            14.,
            true,
            WHITE,
        );
        c.fit_text(
            rect(100., y + height * 0.69 - 10., b.w - 126., 20.),
            &line.text,
            13.,
            false,
            MUTED,
        );
    }
    let detail = if page.total == 0 {
        if chat {
            "Twitch, YouTube and TikTok"
        } else {
            "Twitch and YouTube"
        }
        .to_string()
    } else {
        format!(
            "{}–{} of {}   ·   Scroll for history",
            data.offset + 1,
            data.offset + page.lines.len(),
            page.total
        )
    };
    c.text(17., b.h - 37., &detail, 12., false, MUTED);
    c.text(
        17.,
        b.h - 16.,
        if data.hide == Some(true) {
            "Windows capture exclusion requested"
        } else {
            "Keep this window off the captured display."
        },
        12.,
        false,
        MUTED,
    );
    for p in c.pixels.data_mut().as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -t,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    SetDIBitsToDevice(
        dc,
        0,
        0,
        w as _,
        t as _,
        0,
        0,
        0,
        t as _,
        c.pixels.data().as_ptr().cast(),
        &bmi,
        DIB_RGB_COLORS,
    );
}
unsafe extern "system" fn procedure(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(feed) = [Feed::Chat, Feed::Alerts]
        .into_iter()
        .find(|&feed| popout(feed).with(|p| p.handle.get() == h))
    else {
        return DefWindowProcW(h, msg, w, l);
    };
    let slot = popout(feed);
    match msg {
        WM_PAINT => {
            let mut p = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut p);
            slot.with(|p| paint(h, dc, feed, &mut p.data.borrow_mut()));
            let _ = EndPaint(h, &p);
        }
        WM_TIMER | WM_MOVE | WM_SIZE | WM_MOUSEWHEEL => {
            if !IsIconic(h).as_bool() {
                let delta = if msg != WM_MOUSEWHEEL {
                    0
                } else if (w.0 >> 16) as i16 > 0 {
                    -1
                } else {
                    1
                };
                slot.with(|p| refresh(h, feed, &mut p.data.borrow_mut(), delta));
                if msg == WM_SIZE {
                    let _ = InvalidateRect(h, None, false);
                }
            }
        }
        WM_LBUTTONUP => {
            let link = slot.with(|p| {
                let data = p.data.borrow();
                let mut bounds = RECT::default();
                GetClientRect(h, &mut bounds).ok()?;
                let (width, height) = (bounds.right as f32, bounds.bottom as f32);
                let scale = scale(h, &data, bounds);
                let area = link_area(rect(0., 0., width / scale, height / scale));
                data.link.filter(|_| {
                    area.contains(l.0 as i16 as f32 / scale, (l.0 >> 16) as i16 as f32 / scale)
                })
            });
            if let Some(tab) = link {
                with_window(|window| {
                    if window.ui.page == Page::Studio {
                        if IsIconic(window.h).as_bool() {
                            let _ = ShowWindow(window.h, SW_RESTORE);
                        }
                        let _ = SetForegroundWindow(window.h);
                        window.act(Action::Open(Page::Audience(tab)));
                    }
                });
            }
        }
        WM_GETMINMAXINFO => {
            (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 370, y: 350 };
        }
        WM_DESTROY => {
            slot.with(|p| {
                p.handle.set(HWND::default());
                p.data.replace(Data::default());
            });
        }
        _ => return default_proc(h, msg, w, l),
    }
    LRESULT(0)
}
