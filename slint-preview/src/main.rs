#![windows_subsystem = "windows"]
use serde::{Deserialize, Serialize};
use slint::winit_030::{winit, EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, Image, ModelRc, PhysicalPosition, Timer, TimerMode, VecModel};
use std::os::windows::ffi::OsStrExt;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
slint::include_modules!();
mod added_time;
mod attachment_panel;
mod attachments;
mod attention;
mod benchmark;
mod clipboard;
mod deletion;
mod diagnostics;
mod drop_import;
mod drop_target;
mod hotkey;
mod list;
mod panel;
mod panel_check;
mod pet_shape;
mod placement;
use placement::{place, place_at_startup, restore_pet_position};
mod rail;
mod reminders;
mod snap;
mod storage;
mod store;
mod tray;
use store::*;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn sync(ui: &PocketWindow, pet: &PetWindow, store: &mut Store) {
    let previews = card_previews(ui);
    sync_with_previews(ui, pet, store, &previews);
}
fn card_previews(ui: &PocketWindow) -> HashMap<String, Image> {
    use slint::Model;
    ui.get_cards()
        .iter()
        .filter(|card| !card.preview_key.is_empty())
        .map(|card| (card.preview_key.to_string(), card.preview))
        .collect()
}
fn sync_with_previews(
    ui: &PocketWindow,
    pet: &PetWindow,
    store: &mut Store,
    previews: &HashMap<String, Image>,
) {
    let now = reminders::now();
    panel::refresh_clock(ui);
    ui.set_reminder_label(reminders::label(store.buffer.remind_at, now).into());
    if ui.get_draft().as_str() != store.buffer.text {
        ui.set_draft(store.buffer.text.clone().into());
    }
    ui.set_can_save(store.buffer.has_content());
    ui.set_reminder_count(
        store
            .data
            .notes
            .iter()
            .filter(|n| !n.done && n.remind_at.is_some())
            .count() as i32,
    );
    ui.set_has_draft_reminder(store.buffer.remind_at.is_some());
    ui.set_done_count(store.data.notes.iter().filter(|n| n.done).count() as i32);
    ui.set_has_attachment(!store.buffer.images.is_empty() || !store.buffer.files.is_empty());
    ui.set_file_count(store.buffer.files.len() as i32);
    ui.set_attachment_count(store.buffer.images.len() as i32);
    ui.set_attachment(
        store
            .buffer
            .images
            .first()
            .cloned()
            .map(|n| store.thumbnail(&n))
            .unwrap_or_default(),
    );
    let count = store.data.notes.iter().filter(|n| !n.done).count() as i32;
    ui.set_pending_count(count);
    pet.set_count(count);
    let old_due = pet.get_due_count();
    pet.set_due_count(
        store
            .data
            .notes
            .iter()
            .filter(|n| reminders::is_due(n.remind_at, n.done, now))
            .count() as i32,
    );
    if pet.get_due_count() > old_due
        && !ui.get_revealed()
        && !pet.get_drop_busy()
        && !pet.get_desktop_hidden()
    {
        let label = store
            .data
            .notes
            .iter()
            .find(|n| reminders::is_due(n.remind_at, n.done, now))
            .map(|n| {
                if n.text.is_empty() {
                    "查看这条记录".to_string()
                } else {
                    n.text.chars().take(8).collect()
                }
            })
            .unwrap_or_default();
        nudge(pet, format!("提醒：{label}"));
    }
    refresh_cards(ui, store, previews, now);
    if pet.get_can_undo() && store.undo.is_none() {
        pet.set_can_undo(false);
        pet.set_toast("".into());
    }
    ui.set_delete_undo(store.deletion_count() > 0);
    ui.set_completion_undo(store.completion.as_ref().is_some_and(|u| {
        Instant::now() < u.deadline && store.data.notes.get(u.index) == Some(&u.after)
    }));
    let next = reminders::next_delay(
        store
            .data
            .notes
            .iter()
            .filter(|n| !n.done)
            .filter_map(|n| n.remind_at),
        now,
    );
    ui.invoke_schedule_reminders(next.map(|d| d.as_secs_f32()).unwrap_or(-1.0));
    sync_rail(pet, store, now, ui.get_completion_undo());
}

fn sync_rail(pet: &PetWindow, store: &Store, now: u64, can_undo: bool) {
    // RailCard.id remains the transient callback index; key survives structural changes.
    let rail_notes = store
        .data
        .notes
        .iter()
        .enumerate()
        .filter_map(|(id, _)| {
            let original = store.visible_note(id);
            (!original.done).then(|| RailCard {
                id: id as i32,
                key: original.id.to_string().into(),
                body: original.summary().into(),
                added: added_time::relative(original.created_at, now).into(),
                created: original
                    .created_at
                    .map(|t| t.to_string())
                    .unwrap_or_default()
                    .into(),
                completing: store.finishing.contains_key(&id),
            })
        })
        .collect::<Vec<_>>();
    pet.set_rail_notes(ModelRc::new(VecModel::from(rail_notes)));
    pet.set_rail_undo(can_undo);
    pet.invoke_rail_updated();
}
fn refresh_cards(
    ui: &PocketWindow,
    store: &mut Store,
    previews: &HashMap<String, Image>,
    now: u64,
) {
    use slint::Model;
    let query = ui.get_search_text();
    let rows = list::rows(
        store,
        ui.get_section(),
        ui.get_searching().then_some(query.as_str()),
        now,
        ui.get_editing_id(),
    );
    if ui.get_searching() {
        // A reminder becoming due or a quick capture can reorder search results.
        // Keep Enter pointed at the displayed selection across that refresh.
        let current = ui.get_result_index() as usize;
        let selected = ui
            .get_cards()
            .row_data(current)
            .and_then(|c| rows.iter().position(|&i| i == c.id as usize))
            .unwrap_or_else(|| current.min(rows.len().saturating_sub(1)));
        ui.set_result_index(selected as i32);
    }
    let mut cards = Vec::with_capacity(rows.len());
    for i in rows {
        let key = store
            .visible_note(i)
            .images
            .first()
            .cloned()
            .unwrap_or_default();
        let preview = if key.is_empty() {
            Image::default()
        } else {
            previews
                .get(&key)
                .cloned()
                .unwrap_or_else(|| store.thumbnail(&key))
        };
        let n = store.visible_note(i);
        let snap = store.snaps.get(&i);
        let body = n.summary();
        cards.push(CardData {
            id: i as i32,
            multiline: body.contains('\n')
                || body
                    .chars()
                    .nth(if n.images.is_empty() { 17 } else { 14 })
                    .is_some(),
            snap_ready: snap.is_some(),
            snap_running: snap.is_some_and(|s| s.running),
            snap_layers: snap.map(|s| s.layers.clone()).unwrap_or_default(),
            snap_backdrop: snap.map(|s| s.backdrop.clone()).unwrap_or_default(),
            snap_x: snap.map_or(0., |s| s.x),
            snap_y: snap.map_or(0., |s| s.y),
            snap_width: snap.map_or(0., |s| s.width),
            snap_height: snap.map_or(0., |s| s.height),
            frozen_height: store.snap_rects.get(&i).map_or(0., |r| r[3]),
            dissolving: store.finishing.contains_key(&i),
            collapsing: store
                .finishing
                .get(&i)
                .is_some_and(|(_, collapse, _)| *collapse),
            body: body.into(),
            preview,
            preview_key: key.into(),
            has_image: !n.images.is_empty(),
            image_count: n.images.len() as i32,
            file_count: n.files.len() as i32,
            file_name: n
                .files
                .first()
                .map(|file| file.name.as_str())
                .unwrap_or_default()
                .into(),
            done: n.done,
            due: reminders::is_due(n.remind_at, n.done, now),
            reminder: if n.done || n.remind_at.is_none() {
                "".into()
            } else {
                reminders::label(n.remind_at, now).into()
            },
        });
    }

    // Structural changes only touch the changed range. In particular, typing
    // into search must not perform a linear scan for every result.
    let current = ui.get_cards();
    if let Some(model) = current.as_any().downcast_ref::<VecModel<CardData>>() {
        let old_len = model.row_count();
        let same = |old, new: usize| model.row_data(old).is_some_and(|c| c.id == cards[new].id);
        let prefix = (0..old_len.min(cards.len()))
            .take_while(|&i| same(i, i))
            .count();
        let suffix = (0..old_len.min(cards.len()) - prefix)
            .take_while(|&i| same(old_len - 1 - i, cards.len() - 1 - i))
            .count();
        if old_len - prefix - suffix > 4 || cards.len() - prefix - suffix > 4 {
            model.set_vec(cards);
        } else {
            for _ in prefix..old_len - suffix {
                model.remove(prefix);
            }
            let len = cards.len();
            for (row, card) in cards.into_iter().enumerate() {
                if (prefix..len - suffix).contains(&row) {
                    model.insert(row, card);
                } else if model.row_data(row).as_ref() != Some(&card) {
                    model.set_row_data(row, card);
                }
            }
        }
    } else {
        ui.set_cards(ModelRc::new(VecModel::from(cards)));
    }
}
fn rgba_image(pixels: &image::RgbaImage) -> Image {
    Image::from_rgba8(
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            pixels.as_raw(),
            pixels.width(),
            pixels.height(),
        ),
    )
}
fn capture_snap(ui: &PocketWindow, rect: [f32; 6], seed: u32) -> Result<SnapVisual> {
    ui.set_capturing(true);
    let frame_result = ui.window().take_snapshot();
    ui.set_capturing(false);
    capture_frame(frame_result?, ui.window().scale_factor(), rect, seed)
}
fn capture_frame(
    frame: slint::SharedPixelBuffer<slint::Rgba8Pixel>,
    scale: f32,
    rect: [f32; 6],
    seed: u32,
) -> Result<SnapVisual> {
    let started = Instant::now();
    let [x, y, w, h, clip_top, clip_bottom] = rect;
    if !rect.iter().all(|v| v.is_finite()) || w < 1. || h < 1. || scale <= 0. {
        return Err("卡片坐标无效".into());
    }
    let left = (x * scale).round().clamp(0., frame.width() as f32) as u32;
    let top = (y.max(clip_top) * scale)
        .round()
        .clamp(0., frame.height() as f32) as u32;
    let right = ((x + w) * scale).round().clamp(0., frame.width() as f32) as u32;
    let bottom = ((y + h).min(clip_bottom) * scale)
        .round()
        .clamp(0., frame.height() as f32) as u32;
    if right <= left || bottom <= top {
        return Err("卡片已不在可见区域".into());
    }
    let mut crop = image::RgbaImage::new(right - left, bottom - top);
    for py in 0..crop.height() {
        for px in 0..crop.width() {
            let local_x = (left + px) as f32 / scale - x;
            let local_y = (top + py) as f32 / scale - y;
            let radius = 16f32.min(w / 2.).min(h / 2.);
            let dx = local_x - local_x.clamp(radius, w - radius);
            let dy = local_y - local_y.clamp(radius, h - radius);
            if dx * dx + dy * dy > radius * radius {
                continue;
            }
            let offset =
                (((top + py) as usize * frame.width() as usize) + (left + px) as usize) * 4;
            crop.put_pixel(
                px,
                py,
                image::Rgba(frame.as_bytes()[offset..offset + 4].try_into()?),
            );
        }
    }
    let width = crop.width() as f32 / scale;
    let height = crop.height() as f32 / scale;
    let split = snap::split(crop, seed);
    let bytes = split.backdrop.as_raw().len() * (snap::LAYERS + 1);
    let backdrop = rgba_image(&split.backdrop);
    let layers = split
        .layers
        .into_iter()
        .enumerate()
        .map(|(i, pixels)| DustLayer {
            picture: rgba_image(&pixels),
            delay: i as f32 / (snap::LAYERS - 1) as f32 * 0.36,
            drift_x: 38. + ((i * 17 + 7) % 43) as f32,
            drift_y: -18. - ((i * 13 + 3) % 35) as f32,
            swirl: ((i * 11 % 15) as f32) - 7.,
        })
        .collect::<Vec<_>>();
    Ok(SnapVisual {
        backdrop,
        layers: ModelRc::new(VecModel::from(layers)),
        x: left as f32 / scale - x,
        y: top as f32 / scale - y,
        width,
        height,
        running: false,
        bytes,
        prepare_ms: started.elapsed().as_secs_f64() * 1000.,
    })
}
fn finish_snap_later(
    ui: &PocketWindow,
    pet: &PetWindow,
    state: Rc<RefCell<Store>>,
    i: usize,
    deadline: Instant,
) {
    let weak = ui.as_weak();
    let animal = pet.as_weak();
    let phase_state = state.clone();
    Timer::single_shot(Duration::from_millis(1160), move || {
        let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
            return;
        };
        let mut s = phase_state.borrow_mut();
        if let Some((_, collapse, token)) = s.finishing.get_mut(&i) {
            if *token == deadline {
                *collapse = true;
            }
        }
        sync(&ui, &pet, &mut s);
    });
    let weak = ui.as_weak();
    let animal = pet.as_weak();
    Timer::single_shot(Duration::from_millis(1380), move || {
        let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
            return;
        };
        let mut s = state.borrow_mut();
        if s.finishing
            .get(&i)
            .is_some_and(|(_, _, token)| *token == deadline)
        {
            s.finishing.remove(&i);
            s.snaps.remove(&i);
            s.snap_rects.remove(&i);
            if ui.get_expanded_id() == i as i32 {
                ui.set_expanded_id(-1);
            }
        }
        sync(&ui, &pet, &mut s);
        place(&ui, &pet);
        pet.set_happy(false);
        pet.set_celebrating(false);
    });
}
fn nudge(pet: &PetWindow, message: String) {
    let token = pet.get_nudge_token().wrapping_add(1);
    pet.set_nudge_token(token);
    pet.set_nudge_text(message.into());
    pet.set_nudging(true);
    let weak = pet.as_weak();
    Timer::single_shot(Duration::from_millis(450), move || {
        if let Some(p) = weak.upgrade() {
            if p.get_nudge_token() == token {
                p.set_nudging(false);
            }
        }
    });
    let weak = pet.as_weak();
    Timer::single_shot(Duration::from_secs(7), move || {
        if let Some(p) = weak.upgrade() {
            if p.get_nudge_token() == token {
                p.set_nudge_text("".into());
                p.set_nudging(false);
            }
        }
    });
}
fn reveal(ui: &PocketWindow, pet: &PetWindow) {
    let _ = ui.show();
    place(ui, pet);
    ui.set_revealed(true);
    ui.invoke_viewed();
    if diagnostics::isolated() {
        // Exercise Slint's normal focus chain without taking the desktop focus.
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
    } else {
        ui.window()
            .with_winit_window(|window| window.focus_window());
    }
    ui.invoke_focus_active();
}
fn refresh_and_reveal(ui: &PocketWindow, pet: &PetWindow, store: &Rc<RefCell<Store>>) {
    sync(ui, pet, &mut store.borrow_mut());
    ui.set_task_scroll_offset(0.0);
    reveal(ui, pet);
}
fn hide(ui: &PocketWindow) {
    ui.invoke_close_menus();
    if ui.get_zoom_open() {
        ui.invoke_close_image();
    }
    ui.set_revealed(false);
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_millis(170), move || {
        if let Some(ui) = weak.upgrade() {
            if !ui.get_revealed() {
                let _ = ui.hide();
            }
        }
    });
}
fn report(ui: &PocketWindow, error: impl std::fmt::Display) {
    ui.set_notice(format!("未保存：{error}").into());
}
fn toast(pet: &PetWindow, timer: &Timer, text: &str, undo: bool, error: bool) {
    pet.set_toast(text.into());
    pet.set_can_undo(undo);
    pet.set_toast_error(error);
    let weak = pet.as_weak();
    let duration = if undo || error {
        UNDO_DURATION
    } else {
        Duration::from_millis(1500)
    };
    timer.start(TimerMode::SingleShot, duration, move || {
        if let Some(pet) = weak.upgrade() {
            pet.set_toast("".into());
            pet.set_can_undo(false);
            pet.set_toast_error(false);
        }
    });
}
async fn create_drop_target(
    ui: &PocketWindow,
    pet: &PetWindow,
    store: &Rc<RefCell<Store>>,
    import_result: &std::sync::Arc<std::sync::Mutex<Option<std::result::Result<Note, String>>>>,
    toast_timer: &Rc<Timer>,
) -> Result<Option<drop_target::Registration>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let native = pet.window().winit_window().await?;
    let hwnd = match native.window_handle()?.as_raw() {
        RawWindowHandle::Win32(h) => windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _),
        _ => return Err("无法取得小猫窗口句柄".into()),
    };
    let weak = ui.as_weak();
    let animal = pet.as_weak();
    let result = import_result.clone();
    let dir = store.borrow().dir.clone();
    let timer = toast_timer.clone();
    Ok(
        match drop_target::Registration::new(hwnd, move |event| {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return false;
            };
            match event {
                drop_target::Event::Hover(active) => {
                    pet.set_drop_hover(active && !pet.get_drop_busy());
                    !pet.get_drop_busy()
                }
                drop_target::Event::Dropped(payload) => {
                    if pet.get_drop_busy() {
                        return false;
                    }
                    let payload = match payload {
                        Ok(payload) => payload,
                        Err(error) => {
                            ui.set_notice(format!("未收下：{error}").into());
                            toast(&pet, &timer, "未收下 · 点击查看", false, true);
                            return false;
                        }
                    };
                    pet.set_drop_busy(true);
                    ui.set_drop_busy(true);
                    let result = result.clone();
                    let dir = dir.clone();
                    let weak = weak.clone();
                    let spawn = std::thread::Builder::new()
                        .name("drop-import".into())
                        .spawn(move || {
                            let imported = drop_import::import(payload, &dir);
                            *result.lock().unwrap() = Some(imported);
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = weak.upgrade() {
                                    ui.invoke_drop_ready();
                                }
                            });
                        });
                    if let Err(error) = spawn {
                        pet.set_drop_busy(false);
                        ui.set_drop_busy(false);
                        ui.set_notice(format!("无法开始收下：{error}").into());
                        toast(&pet, &timer, "未收下 · 点击查看", false, true);
                        return false;
                    }
                    true
                }
            }
        }) {
            Ok(registration) => Some(registration),
            Err(error) => {
                ui.set_notice(format!("拖放不可用：{error}").into());
                toast(pet, toast_timer, "拖放不可用 · 查看", false, true);
                None
            }
        },
    )
}
fn run() -> Result<()> {
    use winit::platform::windows::WindowAttributesExtWindows;
    if std::env::args().any(|a| a == "--benchmark") {
        return benchmark::run();
    }
    if std::env::args().any(|a| a == "--quit") {
        tray::request_exit()?;
        return Ok(());
    }
    let snapshot = std::env::args().any(|a| a == "--snapshot");
    let custom_output = diagnostics::argument("--snapshot-output")?;
    if custom_output.is_some() && !snapshot {
        return Err("--snapshot-output 只能与 --snapshot 一起使用".into());
    }
    let _instance = if snapshot {
        None
    } else {
        match tray::Instance::acquire()? {
            Some(guard) => Some(guard),
            None => return Ok(()),
        }
    };
    let dir = if snapshot {
        diagnostics::preview_dir()
    } else {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA 不可用")?)
            .join("PocketPetSlintPreview")
    };
    if custom_output.is_some() {
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir(&dir)?;
    }
    let loaded_preferences = if snapshot {
        storage::Loaded {
            value: tray::Preferences::default(),
            notice: None,
        }
    } else {
        tray::Preferences::load_with_recovery(&dir)?
    };
    let preferences = loaded_preferences.value;
    let tray_check = std::env::args().any(|a| a == "--tray-check");
    let tray = if snapshot && !tray_check {
        None
    } else {
        Some(tray::Tray::new(preferences.topmost)?)
    };
    let owner = tray.as_ref().map(|t| t.control().owner());
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(move |attributes| {
            let attributes = attributes
                .with_drag_and_drop(false)
                .with_skip_taskbar(true)
                .with_active(!snapshot);
            if let Some(owner) = owner {
                attributes.with_owner_window(owner)
            } else {
                attributes
            }
        })
        .select()?;
    let _test_cursor = snapshot.then(rail::CursorRestore::new);
    let mut data = Store::load(dir)?;
    let recovery_notice = [data.recovery_notice.take(), loaded_preferences.notice]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
    if snapshot {
        data.data = Data::default();
        data.data.notes = vec![
            Note {
                created_at: Some(reminders::now() - 7_200),
                text: "回复小王的接口问题".into(),
                ..Note::default()
            },
            Note {
                created_at: Some(reminders::now() - 2_400),
                text: "看一下登录页 PR\ngithub.com/team/pull/42".into(),
                ..Note::default()
            },
            Note {
                created_at: Some(reminders::now() - 420),
                remind_at: Some(reminders::now() + 1800),
                text: "整理测试结果，发给同事".into(),
                ..Note::default()
            },
        ];
        data.data.normalize()?;
        data.buffer.text = "下午帮小王看一下登录接口，\n顺便确认超时重试逻辑。".into();
    }
    let store = Rc::new(RefCell::new(data));
    let ui = PocketWindow::new()?;
    let pet = PetWindow::new()?;
    pet_shape::install(&pet)?;
    pet.set_topmost(preferences.topmost);
    ui.set_topmost(preferences.topmost);
    if preferences.show_done && store.borrow().data.notes.iter().any(|n| n.done) {
        ui.set_section(Section::Completed);
    }
    let preferences = Rc::new(RefCell::new(preferences));
    panel::install(&ui, &pet, &store, &preferences);
    {
        let state = store.clone();
        let weak = ui.as_weak();
        ui.on_copy_text(move |id| {
            let Some(ui) = weak.upgrade() else { return };
            let s = state.borrow();
            let Some(note) = s.data.notes.get(id as usize) else {
                return;
            };
            let edited = ui.get_edit_body();
            let text = if ui.get_editing_id() == id {
                edited.as_str()
            } else {
                &note.text
            };
            if text.trim().is_empty() {
                ui.set_notice("这条记录没有可复制的文字".into());
                return;
            }
            match arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
                Ok(()) => ui.set_notice("文字已复制".into()),
                Err(e) => ui.set_notice(format!("无法复制：{e}").into()),
            }
        });
    }
    deletion::install(&ui, &pet, store.clone());
    attachment_panel::install(&ui, &pet, &store);
    let notice_timer = Rc::new(Timer::default());
    {
        let timer = notice_timer.clone();
        let weak = ui.as_weak();
        ui.on_notice_updated(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let message = ui.get_notice();
            if message.is_empty()
                || ui.get_notice_open()
                || message.starts_with("已从备份")
                || message.starts_with("显示偏好文件损坏")
            {
                timer.stop();
                return;
            }
            let seconds = if ui.get_delete_undo() {
                10
            } else if ui.get_completion_undo() {
                6
            } else if message.starts_with("未") || message.starts_with("无法") {
                8
            } else {
                3
            };
            let weak = ui.as_weak();
            timer.start(
                TimerMode::SingleShot,
                Duration::from_secs(seconds),
                move || {
                    if let Some(ui) = weak.upgrade() {
                        if ui.get_notice() == message {
                            ui.set_notice("".into());
                        }
                    }
                },
            );
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        ui.on_preview_image(move |id, index| {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return;
            };
            let s = state.borrow();
            let Some(note) = (if id < 0 {
                Some(&s.buffer)
            } else {
                s.data.notes.get(id as usize)
            }) else {
                return;
            };
            let Some(name) = note.images.get(index as usize) else {
                return;
            };
            let result = (|| -> Result<Image> {
                let path = attachments::resolve(&s.dir, "images", name)
                    .ok_or("图片副本不存在或路径无效")?;
                let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
                let mut limits = image::Limits::default();
                limits.max_alloc = Some(64 * 1024 * 1024);
                limits.max_image_width = Some(16384);
                limits.max_image_height = Some(16384);
                reader.limits(limits);
                Ok(rgba_image(
                    &reader.decode()?.thumbnail(1200, 1200).to_rgba8(),
                ))
            })();
            match result {
                Ok(image) => {
                    ui.set_zoom_image(image);
                    ui.set_zoom_note(id);
                    ui.set_zoom_index(index);
                    ui.set_zoom_count(note.images.len() as i32);
                    ui.set_zoom_open(true);
                    ui.set_menu_open(false);
                    place(&ui, &pet);
                }
                Err(e) if ui.get_attachments_open() => {
                    ui.set_attachment_message(format!("无法查看图片：{e}").into())
                }
                Err(e) => ui.set_notice(format!("无法查看图片：{e}").into()),
            }
        });
    }
    {
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        ui.on_close_image(move || {
            if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                ui.set_zoom_open(false);
                ui.set_zoom_image(Image::default());
                ui.invoke_focus_active();
                place(&ui, &pet);
            }
        });
    }

    // The panel only needs to update the evening shortcut at the minute boundary.
    // A note's creation time is formatted once when the detail is opened.
    {
        let timer = Timer::default();
        let weak = ui.as_weak();
        ui.on_time_visibility(move || {
            timer.stop();
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_revealed() {
                panel::refresh_clock(&ui);
                let weak = weak.clone();
                timer.start(TimerMode::Repeated, Duration::from_secs(60), move || {
                    if let Some(ui) = weak.upgrade() {
                        panel::refresh_clock(&ui);
                    }
                });
            }
        });
    }
    let reminder_timer = Rc::new(Timer::default());
    {
        let timer = reminder_timer.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        let state = store.clone();
        ui.on_schedule_reminders(move |seconds| {
            if seconds < 0.0 {
                timer.stop();
                return;
            }
            let weak = weak.clone();
            let animal = animal.clone();
            let state = state.clone();
            timer.start(
                TimerMode::SingleShot,
                Duration::from_secs_f32(seconds.max(1.0)),
                move || {
                    if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                        sync(&ui, &pet, &mut state.borrow_mut());
                    }
                },
            );
        });
    }
    panel::install_reminders(&ui, &pet, &store);
    sync(&ui, &pet, &mut store.borrow_mut());
    let save_timer = Rc::new(Timer::default());
    let toast_timer = Rc::new(Timer::default());
    if !recovery_notice.is_empty() {
        ui.set_notice(recovery_notice.into());
        toast(&pet, &toast_timer, "数据已恢复 · 查看", false, true);
    }
    let attention_clock = Instant::now();
    let attention = Rc::new(RefCell::new(attention::Attention::new(0)));
    {
        let policy = attention.clone();
        let animal = pet.as_weak();
        ui.on_viewed(move || {
            policy
                .borrow_mut()
                .viewed(attention_clock.elapsed().as_secs());
            if let Some(p) = animal.upgrade() {
                p.set_nudge_token(p.get_nudge_token().wrapping_add(1));
                p.set_nudge_text("".into());
                p.set_nudging(false);
            }
        });
    }
    let attention_timer = Timer::default();
    {
        let policy = attention.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        attention_timer.start(TimerMode::Repeated, Duration::from_secs(30), move || {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return;
            };
            let busy = pet.get_desktop_hidden()
                || pet.get_drop_busy()
                || pet.get_drop_hover()
                || !pet.get_toast().is_empty()
                || pet.get_due_count() > 0
                || ui.get_completion_undo();
            if policy.borrow_mut().tick(
                attention_clock.elapsed().as_secs(),
                pet.get_count() > 0,
                ui.get_revealed(),
                busy,
            ) {
                nudge(&pet, format!("{} 件待办，空了看看", pet.get_count()));
            }
        });
    }

    let import_result = std::sync::Arc::new(std::sync::Mutex::new(
        None::<std::result::Result<Note, String>>,
    ));
    {
        let result = import_result.clone();
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        let timer = toast_timer.clone();
        ui.on_drop_ready(move || {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return;
            };
            ui.set_drop_busy(false);
            pet.set_drop_busy(false);
            let Some(result) = result.lock().unwrap().take() else {
                return;
            };
            let mut s = state.borrow_mut();
            match result.and_then(|note| {
                let copy = note.clone();
                s.capture_note(note).map_err(|e| {
                    drop_import::discard(&copy, &s.dir);
                    e.to_string()
                })
            }) {
                Ok(()) => {
                    sync(&ui, &pet, &mut s);
                    ui.set_notice("拖入内容已收下".into());
                    toast(&pet, &timer, "已收下 · 点击撤销", true, false);
                    pet.set_happy(true);
                    let weak = pet.as_weak();
                    Timer::single_shot(Duration::from_millis(420), move || {
                        if let Some(pet) = weak.upgrade() {
                            pet.set_happy(false);
                        }
                    });
                }
                Err(error) => {
                    ui.set_notice(format!("未收下：{error}").into());
                    toast(&pet, &timer, "未收下 · 点击查看", false, true);
                }
            }
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let timer = save_timer.clone();
        ui.on_draft_edited(move |text| {
            let mut s = state.borrow_mut();
            s.buffer.text = text.into();
            if let Some(ui) = weak.upgrade() {
                ui.set_can_save(s.buffer.has_content());
            }
            let state = state.clone();
            let weak = weak.clone();
            timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(600),
                move || {
                    if let Err(e) = state.borrow_mut().flush_input() {
                        if let Some(ui) = weak.upgrade() {
                            report(&ui, e);
                        }
                    }
                },
            );
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        ui.on_save(move || {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return;
            };
            let mut s = state.borrow_mut();
            if !s.buffer.has_content() || !panel::commit_editor(&ui, &mut s) {
                return;
            }
            let editing = s.selected.is_some();
            let before = s.data.clone();
            if !editing {
                let mut note = s.buffer.clone();
                note.created_at = Some(reminders::now());
                if let Err(error) = s.allocate_note_id(&mut note) {
                    report(&ui, error);
                    return;
                }
                s.data.notes.push(note);
                s.data.draft = Note::default();
            } else if let Some(i) = s.selected {
                s.data.notes[i] = s.buffer.clone();
            }
            if let Err(e) = save_data(&s.dir, &s.data) {
                s.data = before;
                report(&ui, e);
                return;
            }
            s.selected = None;
            s.buffer = s.data.draft.clone();
            panel::reset_detail(&ui);
            ui.set_section(Section::Pending);
            ui.set_task_scroll_offset(0.);

            if !editing {
                let id = (s.data.notes.len() - 1) as i32;
                ui.set_fresh_id(id);
                ui.set_fresh_settled(false);
                let weak = ui.as_weak();
                Timer::single_shot(Duration::from_millis(32), move || {
                    if let Some(ui) = weak.upgrade() {
                        if ui.get_fresh_id() == id {
                            ui.set_fresh_settled(true);
                        }
                    }
                });
                let weak = ui.as_weak();
                Timer::single_shot(Duration::from_millis(950), move || {
                    if let Some(ui) = weak.upgrade() {
                        if ui.get_fresh_id() == id {
                            ui.set_fresh_id(-1);
                        }
                    }
                });
            }
            sync(&ui, &pet, &mut s);
            pet.set_happy(true);
            let animal = pet.as_weak();
            Timer::single_shot(Duration::from_millis(420), move || {
                if let Some(p) = animal.upgrade() {
                    p.set_happy(false);
                }
            });
            ui.set_notice("已收下".into());
            ui.invoke_focus_active();
            place(&ui, &pet);
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        ui.on_paste_image(move || {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return false;
            };
            let mut s = state.borrow_mut();
            match s.clipboard_image() {
                Ok(Some(note)) => {
                    s.buffer.images.extend(note.images);
                    if let Err(e) = s.flush() {
                        report(&ui, e);
                    }
                    sync(&ui, &pet, &mut s);
                    place(&ui, &pet);
                    true
                }
                Ok(None) => false,
                Err(e) => {
                    ui.set_notice(format!("无法贴入图片：{e}").into());
                    true
                }
            }
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        let timer = toast_timer.clone();
        ui.on_capture(move || {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return;
            };
            let mut s = state.borrow_mut();
            let result = s.clipboard().and_then(|note| s.capture_note(note));
            match result {
                Ok(()) => {
                    sync(&ui, &pet, &mut s);
                    ui.set_notice("剪贴板内容已收下".into());
                    toast(&pet, &timer, "已收下 · 点击撤销", true, false);
                    pet.set_happy(true);
                    let animal = pet.as_weak();
                    Timer::single_shot(Duration::from_millis(420), move || {
                        if let Some(p) = animal.upgrade() {
                            p.set_happy(false);
                        }
                    });
                }
                Err(error) => {
                    ui.set_notice(format!("无法收下：{error}").into());
                    toast(&pet, &timer, "未收下 · 点击查看", false, true);
                }
            }
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        let timer = toast_timer.clone();
        pet.on_undo(move || {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return;
            };
            let mut s = state.borrow_mut();
            if !panel::commit_editor(&ui, &mut s) {
                return;
            }
            match s.undo_capture() {
                Ok(()) => {
                    panel::reset_detail(&ui);
                    sync(&ui, &pet, &mut s);
                    ui.set_notice("已撤销快捷收下".into());
                    toast(&pet, &timer, "已撤销", false, false);
                }
                Err(error) => {
                    ui.set_notice(format!("未撤销：{error}").into());
                    toast(&pet, &timer, "未撤销 · 点击查看", false, true);
                }
            }
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        ui.on_begin_completion(move |id, x, y, w, h, top, bottom| {
            if let Some(ui) = weak.upgrade() {
                {
                    let mut s = state.borrow_mut();
                    if s.finishing.contains_key(&(id as usize)) {
                        return;
                    }
                    if s.data.notes.get(id as usize).is_some_and(|n| !n.done) {
                        s.snap_rects.insert(id as usize, [x, y, w, h, top, bottom]);
                    }
                }
                ui.invoke_toggle(id);
            }
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        ui.on_toggle(move |id| {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return;
            };
            let i = id as usize;
            let mut s = state.borrow_mut();
            if s.finishing.contains_key(&i) || !panel::commit_editor(&ui, &mut s) {
                return;
            }
            let Some(note) = s.data.notes.get(i) else {
                return;
            };
            if note.done {
                if let Err(e) = s.toggle_note(i) {
                    report(&ui, e);
                    return;
                }
                panel::reset_detail(&ui);
                ui.set_notice("已恢复到待办".into());
                sync(&ui, &pet, &mut s);
                ui.invoke_focus_active();
                return;
            }
            if let Err(e) = s.complete(i) {
                report(&ui, e);
                return;
            }
            let deadline = s.completion.as_ref().unwrap().deadline;
            if ui.get_editing_id() == id {
                ui.set_editing_id(-1);
                ui.invoke_focus_active();
            }

            let all_done = s.data.notes.iter().all(|n| n.done);
            ui.set_notice(
                if all_done {
                    "待办已全部完成"
                } else {
                    "已完成 1 条待办"
                }
                .into(),
            );
            pet.set_happy(true);
            pet.set_celebrating(all_done);
            sync(&ui, &pet, &mut s);
            if s.snaps.len() < 3 {
                if let Some(rect) = s.snap_rects.get(&i).copied() {
                    match capture_snap(&ui, rect, id as u32) {
                        Ok(visual) => {
                            s.snaps.insert(i, visual);
                        }
                        Err(e) => {
                            ui.set_notice(format!("已完成（动画未加载：{e}）").into());
                        }
                    }
                }
            }
            sync(&ui, &pet, &mut s);
            if std::env::args().any(|a| a == "--snapshot") {
                if let Some(v) = s.snaps.get(&i) {
                    let _ = fs::write(
                        s.dir.join("snap-metrics.txt"),
                        format!(
                            "layers={} raw_bytes={} capture_and_split_ms={:.2}",
                            snap::LAYERS,
                            v.bytes,
                            v.prepare_ms
                        ),
                    );
                }
            }
            let weak = ui.as_weak();
            let animal = pet.as_weak();
            let moving_state = state.clone();
            Timer::single_shot(Duration::from_millis(32), move || {
                let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                    return;
                };
                let mut s = moving_state.borrow_mut();
                if s.finishing
                    .get(&i)
                    .is_some_and(|(_, _, token)| *token == deadline)
                {
                    if let Some(visual) = s.snaps.get_mut(&i) {
                        visual.running = true;
                    }
                    sync(&ui, &pet, &mut s);
                }
            });
            finish_snap_later(&ui, &pet, state.clone(), i, deadline);
            let weak = ui.as_weak();
            let state = state.clone();
            Timer::single_shot(UNDO_DURATION, move || {
                if let Some(ui) = weak.upgrade() {
                    let mut s = state.borrow_mut();
                    if s.completion
                        .as_ref()
                        .is_some_and(|u| u.deadline == deadline)
                    {
                        s.completion = None;
                        ui.set_completion_undo(false);
                    }
                }
            });
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        ui.on_undo_complete(move || {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return;
            };
            let mut s = state.borrow_mut();
            if !panel::commit_editor(&ui, &mut s) {
                return;
            }
            match s.undo_completion() {
                Ok(()) => ui.set_notice("已恢复待办和原来的提醒".into()),
                Err(e) => report(&ui, e),
            }
            sync(&ui, &pet, &mut s);
            place(&ui, &pet);
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        ui.on_inline_paste(move |id| {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return false;
            };
            let mut s = state.borrow_mut();
            match s.clipboard_image() {
                Ok(Some(note)) => {
                    if let Err(e) =
                        s.update_record(id as usize, |n| n.images.extend(note.images.clone()))
                    {
                        drop_import::discard(&note, &s.dir);
                        report(&ui, e);
                    }
                    sync(&ui, &pet, &mut s);
                    true
                }
                Ok(None) => false,
                Err(e) => {
                    report(&ui, e);
                    true
                }
            }
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        ui.on_dismiss(move || {
            if let Some(ui) = weak.upgrade() {
                if panel::save_inputs(&ui, &mut state.borrow_mut()) {
                    panel::leave_search(&ui);
                    panel::reset_detail(&ui);
                    hide(&ui);
                }
            }
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        ui.on_quit(move || {
            if weak.upgrade().is_some_and(|ui| ui.get_drop_busy()) {
                if let Some(ui) = weak.upgrade() {
                    ui.set_notice("正在收下文件，请稍等再退出".into());
                }
                return;
            }
            if let Some(ui) = weak.upgrade() {
                if !panel::save_inputs(&ui, &mut state.borrow_mut()) {
                    if let Some(pet) = animal.upgrade() {
                        pet.set_desktop_hidden(false);
                        let _ = pet.show();
                        reveal(&ui, &pet);
                    }
                    return;
                }
            }
            let _ = slint::quit_event_loop();
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        pet.on_open_record(move || {
            if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                if ui.get_revealed() {
                    ui.invoke_dismiss();
                } else {
                    refresh_and_reveal(&ui, &pet, &state);
                }
            }
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        pet.on_open_tasks(move || {
            if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                if ui.get_revealed() {
                    ui.invoke_dismiss();
                } else {
                    ui.set_section(Section::Pending);
                    refresh_and_reveal(&ui, &pet, &state);
                }
            }
        });
    }
    let dragging = Rc::new(Cell::new(false));
    let restore = Rc::new(Cell::new(false));
    {
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        let drag = dragging.clone();
        let restore = restore.clone();
        pet.on_drag(move |dx, dy| {
            if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                if !drag.replace(true) {
                    restore.set(ui.get_revealed());
                    let _ = ui.hide();
                }
                let pos = pet.window().position();
                let scale = pet.window().scale_factor();
                pet.window().set_position(PhysicalPosition::new(
                    pos.x + (dx * scale) as i32,
                    pos.y + (dy * scale) as i32,
                ));
                pet.invoke_rail_place();
            }
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        let drag = dragging.clone();
        let settings = preferences.clone();
        pet.on_drag_finished(move || {
            if !drag.replace(false) {
                return;
            }
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return;
            };
            restore_pet_position(&pet);
            let position = pet.window().position();
            let mut next = settings.borrow().clone();
            if next.pet_position != Some([position.x, position.y]) {
                next.pet_position = Some([position.x, position.y]);
                match next.save(&state.borrow().dir) {
                    Ok(()) => *settings.borrow_mut() = next,
                    Err(e) => {
                        report(&ui, e);
                        reveal(&ui, &pet);
                    }
                }
            }
            if restore.replace(false) {
                reveal(&ui, &pet);
            }
        });
    }
    let _hotkey = if snapshot {
        None
    } else {
        let weak = ui.as_weak();
        use hotkey::Shortcut;
        match hotkey::Hotkey::register(move |key| {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    match key {
                        Shortcut::Capture => ui.invoke_capture(),
                        Shortcut::Record => ui.invoke_tray_action(2),
                    }
                }
            });
        }) {
            Ok((hotkey, failed)) => {
                if let Some(key) = failed.first() {
                    let name = if *key == Shortcut::Capture {
                        "Ctrl+Alt+V"
                    } else {
                        "Ctrl+Alt+N"
                    };
                    ui.set_notice(format!("{name} 已被占用，可使用托盘菜单").into());
                    toast(&pet, &toast_timer, "快捷键不可用 · 查看", false, true);
                }
                Some(hotkey)
            }
            Err(error) => {
                ui.set_notice(format!("无法注册 Ctrl+Alt+V 和 Ctrl+Alt+N：{error}").into());
                toast(&pet, &toast_timer, "快捷键不可用 · 查看", false, true);
                None
            }
        }
    };
    let rail_window = rail::install(&ui, &pet, preferences.clone(), store.borrow().dir.clone())?;
    rail_window.set_topmost(preferences.borrow().topmost);
    if let Some(tray) = tray.as_ref() {
        let control = tray.control();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        let view = rail_window.as_weak();
        let state = store.clone();
        let settings = preferences.clone();
        // The native tray thread never touches Slint components or the Store.
        let dispatcher = Rc::new(move |action: tray::Action| {
            let (Some(ui), Some(pet), Some(rail)) =
                (weak.upgrade(), animal.upgrade(), view.upgrade())
            else {
                return;
            };
            match action {
                tray::Action::Show | tray::Action::Record => {
                    pet.set_desktop_hidden(false);
                    let _ = pet.show();
                    restore_pet_position(&pet);
                    if !snapshot {
                        pet.window().with_winit_window(|w| w.focus_window());
                    }
                    if matches!(action, tray::Action::Record) {
                        if !panel::save_inputs(&ui, &mut state.borrow_mut()) {
                            reveal(&ui, &pet);
                            return;
                        }
                        panel::leave_search(&ui);
                        panel::reset_detail(&ui);
                        ui.invoke_close_menus();
                        if ui.get_zoom_open() {
                            ui.invoke_close_image();
                        }
                        ui.set_section(Section::Pending);
                        refresh_and_reveal(&ui, &pet, &state);
                    }
                }
                tray::Action::ToggleVisibility => {
                    if pet.get_desktop_hidden() {
                        pet.set_desktop_hidden(false);
                        let _ = pet.show();
                        restore_pet_position(&pet);
                        if !snapshot {
                            pet.window().with_winit_window(|w| w.focus_window());
                        }
                    } else {
                        if ui.get_drop_busy() {
                            reveal(&ui, &pet);
                            ui.set_notice("正在收下文件，请稍等再隐藏".into());
                            return;
                        }
                        if !panel::save_inputs(&ui, &mut state.borrow_mut()) {
                            reveal(&ui, &pet);
                            return;
                        }
                        panel::leave_search(&ui);
                        panel::reset_detail(&ui);
                        pet.set_desktop_hidden(true);
                        pet.invoke_preview_hover(false);
                        hide(&ui);
                        ui.invoke_rail_status();
                        let _ = rail.hide();
                        let _ = pet.hide();
                    }
                }
                tray::Action::ToggleTopmost => {
                    let mut next = settings.borrow().clone();
                    next.topmost = !pet.get_topmost();
                    if let Err(error) = next.save(&state.borrow().dir) {
                        pet.set_desktop_hidden(false);
                        let _ = pet.show();
                        reveal(&ui, &pet);
                        report(&ui, error);
                    } else {
                        pet.set_topmost(next.topmost);
                        ui.set_topmost(next.topmost);
                        rail.set_topmost(next.topmost);
                        *settings.borrow_mut() = next;
                    }
                }
                tray::Action::Exit => {
                    // Reuse the existing import guard and durable-save path.
                    if ui.get_drop_busy() {
                        pet.set_desktop_hidden(false);
                        let _ = pet.show();
                        reveal(&ui, &pet);
                    }
                    ui.invoke_quit();
                }
            }
            control.state(!pet.get_desktop_hidden(), pet.get_topmost());
        });
        // A Slint callback marshals Send-only native actions to this UI-thread closure.
        let weak = ui.as_weak();
        ui.on_tray_action(move |code| {
            let action = match code {
                0 => tray::Action::Show,
                1 => tray::Action::ToggleVisibility,
                2 => tray::Action::Record,
                3 => tray::Action::ToggleTopmost,
                _ => tray::Action::Exit,
            };
            dispatcher(action);
        });
        tray.on_action(move |action| {
            let code = match action {
                tray::Action::Show => 0,
                tray::Action::ToggleVisibility => 1,
                tray::Action::Record => 2,
                tray::Action::ToggleTopmost => 3,
                tray::Action::Exit => 4,
            };
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_tray_action(code);
                }
            });
        });
    }
    pet.show()?;
    pet.invoke_shape_changed();
    let drop_guard = Rc::new(RefCell::new(None));
    {
        let holder = drop_guard.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        let store = store.clone();
        let import_result = import_result.clone();
        let toast_timer = toast_timer.clone();
        slint::spawn_local(async move {
            if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                match create_drop_target(&ui, &pet, &store, &import_result, &toast_timer).await {
                    Ok(registration) => {
                        *holder.borrow_mut() = registration;
                    }
                    Err(error) => {
                        ui.set_notice(format!("拖放不可用：{error}").into());
                        toast(&pet, &toast_timer, "拖放不可用 · 查看", false, true);
                    }
                }
                if snapshot {
                    let _ = fs::write(
                        store.borrow().dir.join("drop-registration.txt"),
                        if holder.borrow().is_some() {
                            "PASS: native drop target registered"
                        } else {
                            "FAIL: native drop target registration"
                        },
                    );
                }
            }
        })?;
    }
    let initial_position = preferences.borrow().pet_position;
    place_at_startup(&ui, &pet, initial_position);
    pet.invoke_rail_updated();
    pet.invoke_rail_place();
    if snapshot {
        refresh_and_reveal(&ui, &pet, &store);
    } else {
        ui.invoke_rail_status();
    }
    {
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        ui.window().on_winit_window_event(move |_, event| {
            if snapshot && diagnostics::external_input(event) {
                return EventResult::PreventDefault;
            }
            match event {
                winit::event::WindowEvent::Resized(_) => {
                    let weak = weak.clone();
                    let animal = animal.clone();
                    Timer::single_shot(Duration::ZERO, move || {
                        if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                            if ui.get_revealed() {
                                place(&ui, &pet);
                            }
                        }
                    });
                }
                winit::event::WindowEvent::Focused(false) if !snapshot => {
                    let weak = weak.clone();
                    let animal = animal.clone();
                    Timer::single_shot(Duration::from_millis(100), move || {
                        if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                            let focused = ui
                                .window()
                                .with_winit_window(|w| w.has_focus())
                                .unwrap_or(false)
                                || pet
                                    .window()
                                    .with_winit_window(|w| w.has_focus())
                                    .unwrap_or(false);
                            if !focused && ui.get_revealed() {
                                ui.invoke_dismiss();
                            }
                        }
                    });
                }
                winit::event::WindowEvent::CloseRequested => {
                    if let Some(ui) = weak.upgrade() {
                        ui.invoke_dismiss();
                    }
                    return EventResult::PreventDefault;
                }
                _ => {}
            }
            EventResult::Propagate
        });
    }
    // Winit applies the first native resize/DPI events once its event loop starts.
    let initial_ui = ui.as_weak();
    let initial_pet = pet.as_weak();
    Timer::single_shot(Duration::from_millis(30), move || {
        if let (Some(ui), Some(pet)) = (initial_ui.upgrade(), initial_pet.upgrade()) {
            place_at_startup(&ui, &pet, initial_position);
            place(&ui, &pet);
        }
    });
    if snapshot && std::env::args().any(|a| a == "--panel-check") {
        panel_check::start(&ui, &pet, &rail_window, store.clone());
        slint::run_event_loop_until_quit()?;
        return Ok(());
    }
    if snapshot && std::env::args().any(|a| a == "--delete-check") {
        deletion::check(&ui, &pet, store.clone());
        slint::run_event_loop_until_quit()?;
        return Ok(());
    }
    if snapshot && tray_check {
        start_tray_check(&ui, &pet, &rail_window, store.borrow().dir.clone());
        slint::run_event_loop_until_quit()?;
        return Ok(());
    }
    if snapshot && std::env::args().any(|a| a == "--pet-check") {
        ui.invoke_dismiss();
        pet_shape::check(&ui, &pet, store.borrow().dir.clone());
        slint::run_event_loop_until_quit()?;
        return Ok(());
    }
    if snapshot {
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        let state = store.clone();
        let out = store.borrow().dir.clone();
        Timer::single_shot(Duration::from_millis(700), move || {
            if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                let p = pet.window().position();
                let size = pet.window().size();
                let panel = ui.window().position();
                let panel_size = ui.window().size();
                let _ = fs::write(
                    out.join("layout.txt"),
                    format!(
                        "scale={}\npet=({}, {}) {}x{}\npanel=({}, {}) {}x{}\n",
                        pet.window().scale_factor(),
                        p.x,
                        p.y,
                        size.width,
                        size.height,
                        panel.x,
                        panel.y,
                        panel_size.width,
                        panel_size.height,
                    ),
                );
                let result = snapshot_window(ui.window(), &out.join("record.png"))
                    .and_then(|_| snapshot_window(pet.window(), &out.join("pet.png")));
                pet.set_drop_hover(true);
                let _ = snapshot_window(pet.window(), &out.join("drop-hover.png"));
                pet.set_drop_hover(false);
                pet.set_toast("已收下 · 点击撤销".into());
                pet.set_can_undo(true);
                let _ = snapshot_window(pet.window(), &out.join("capture-toast.png"));
                pet.set_toast("".into());
                pet.set_can_undo(false);
                if let Err(e) = result {
                    let _ = fs::write(out.join("snapshot-error.txt"), e.to_string());
                }
                place(&ui, &pet);
                let weak = ui.as_weak();
                let animal = pet.as_weak();
                Timer::single_shot(Duration::from_millis(400), move || {
                    if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                        if let Err(e) = snapshot_window(ui.window(), &out.join("tasks.png")) {
                            let _ = fs::write(out.join("snapshot-error.txt"), e.to_string());
                        }
                        refresh_and_reveal(&ui, &pet, &state);
                        let weak = ui.as_weak();
                        let animal = pet.as_weak();
                        Timer::single_shot(Duration::from_millis(100), move || {
                            if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                                let result = check_input_flow(&ui, &pet, &state);
                                let _ = fs::write(out.join("input-check.txt"), match result {
                                    Ok(()) => "PASS: autofocus, Shift+Enter, Enter saves without closing, card model rebuild and scroll reset, independent inline edit, Escape draft persistence".to_string(),
                                    Err(e) => format!("FAIL: {e}"),
                                });
                                start_completion_check(&ui, &pet, state.clone());
                            }
                        });
                    }
                });
            }
        });
    }
    if snapshot {
        slint::run_event_loop()?;
    } else {
        slint::run_event_loop_until_quit()?;
    }
    Ok(())
}
fn snapshot_window(window: &slint::Window, path: &Path) -> Result<()> {
    let image = window.take_snapshot()?;
    image::save_buffer(
        path,
        image.as_bytes(),
        image.width(),
        image.height(),
        image::ColorType::Rgba8,
    )?;
    Ok(())
}

// Expanding a native region must repaint pixels previously clipped by Windows.
fn redraw_full_window(window: &slint::Window) {
    invalidate_full_window(window);
    window.request_redraw();
}

fn invalidate_full_window(window: &slint::Window) {
    use i_slint_core::lengths::{LogicalPoint, LogicalRect, LogicalSize};
    let size = window.size();
    let scale = window.scale_factor();
    let bounds = LogicalRect::new(
        LogicalPoint::new(0., 0.),
        LogicalSize::new(size.width as f32 / scale, size.height as f32 / scale),
    );
    i_slint_core::window::WindowInner::from_pub(window)
        .window_adapter()
        .renderer()
        .mark_dirty_region(bounds.into());
}

fn check_input_flow(ui: &PocketWindow, pet: &PetWindow, store: &Rc<RefCell<Store>>) -> Result<()> {
    use slint::platform::{Key, WindowEvent};
    fn press(ui: &PocketWindow, text: slint::SharedString) {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
    ui.set_draft("".into());
    ui.invoke_draft_edited("".into());
    // Dispatch real Slint input events: this verifies focus and keyboard routing.
    press(ui, "hello".into());
    if ui.get_draft() != "hello" {
        return Err("input did not receive focus".into());
    }
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Shift.into(),
    });
    press(ui, Key::Return.into());
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Shift.into(),
    });
    press(ui, "world".into());
    if ui.get_draft() != "hello\nworld" {
        return Err("Shift+Enter did not insert newline".into());
    }
    if std::env::args().any(|arg| arg == "--clipboard-check") {
        let before = store.borrow().buffer.images.len();
        ui.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        press(ui, "v".into());
        ui.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
        if store.borrow().buffer.images.len() != before + 1 {
            return Err(format!("Ctrl+V image paste failed: {}", ui.get_notice()).into());
        }
        if ui.get_draft() != "hello\nworld" {
            return Err("image paste changed draft text".into());
        }
        let saved = Store::load(store.borrow().dir.clone())?;
        if saved.data.draft.images.len() != before + 1 {
            return Err("pasted image not persisted".into());
        }
        fs::write(
            store.borrow().dir.join("clipboard-check.txt"),
            "PASS: Ctrl+V received clipboard image, preserved text and persisted attachment",
        )?;
    }
    let count = store.borrow().data.notes.len();
    press(ui, Key::Return.into());
    if store.borrow().data.notes.len() != count + 1 || !ui.get_revealed() {
        return Err("Enter did not save and keep the unified panel open".into());
    }
    ui.set_cards(ModelRc::new(VecModel::from(Vec::<CardData>::new())));
    ui.set_task_scroll_offset(-240.0);
    refresh_and_reveal(ui, pet, store);
    use slint::Model;
    let expected = store
        .borrow()
        .data
        .notes
        .iter()
        .filter(|note| !note.done)
        .count();
    if ui.get_cards().row_count() != expected {
        return Err("reopening did not rebuild the visible card model".into());
    }
    if ui.get_task_scroll_offset() != 0.0 {
        return Err("reopening did not scroll to the first visible card".into());
    }
    press(ui, "核对明天的会议时间".into());
    let id = count as i32;
    ui.invoke_edit(id);
    if ui.get_expanded_id() != id || ui.get_draft() != "核对明天的会议时间" {
        return Err("inline edit replaced the new-record draft".into());
    }
    if ui.get_editing_id() != -1 {
        return Err("record should open in reading mode".into());
    }
    ui.set_editing_id(id);
    let before = ui.get_edit_body();
    press(ui, "x".into());
    if ui.get_edit_body() == before {
        return Err("inline editor did not receive keyboard input".into());
    }
    ui.set_edit_body("把新版接口说明发给小王".into());
    ui.invoke_inline_text(id, "把新版接口说明发给小王".into());
    snapshot_window(ui.window(), &store.borrow().dir.join("inline-edit.png"))?;
    ui.invoke_finish_edit();
    let saved = Store::load(store.borrow().dir.clone())?;
    if saved.data.notes[id as usize].text != "把新版接口说明发给小王"
        || store.borrow().buffer.text != "核对明天的会议时间"
    {
        return Err("inline edit did not persist independently".into());
    }
    snapshot_window(ui.window(), &store.borrow().dir.join("detail.png"))?;
    ui.invoke_edit(id);
    {
        let mut s = store.borrow_mut();
        let notes = std::mem::take(&mut s.data.notes);
        let buffer = std::mem::take(&mut s.buffer);
        sync(ui, pet, &mut s);
        place(ui, pet);
        snapshot_window(ui.window(), &s.dir.join("empty-panel.png"))?;
        s.data.notes = notes;
        s.buffer = buffer;
        sync(ui, pet, &mut s);
        place(ui, pet);
    }
    press(ui, Key::Escape.into());
    let saved = Store::load(store.borrow().dir.clone())?;
    if saved.data.draft.text != "核对明天的会议时间" || ui.get_revealed() {
        return Err("Escape did not preserve draft".into());
    }
    Ok(())
}
fn start_completion_check(ui: &PocketWindow, pet: &PetWindow, state: Rc<RefCell<Store>>) {
    {
        let mut s = state.borrow_mut();
        let demo = image::RgbaImage::from_fn(180, 110, |x, y| {
            if y < 22 {
                image::Rgba([55, 80, 115, 255])
            } else if y > 45 && y < 92 && x > 18 && x < 155 && x % 35 < 22 {
                image::Rgba([70 + (x % 100) as u8, 155, 190, 255])
            } else {
                image::Rgba([233, 240, 247, 255])
            }
        });
        let name = "snap-demo.png";
        demo.save(s.dir.join("images").join(name)).unwrap();
        if let Some(note) = s.data.notes.last_mut() {
            note.text = "确认这张截图，发给同事".into();
            note.images = vec![name.into()];
        }
        s.flush().unwrap();
        sync(ui, pet, &mut s);
    }
    refresh_and_reveal(ui, pet, &state);
    let weak = ui.as_weak();
    let check_state = state.clone();
    Timer::single_shot(Duration::from_millis(60), move || {
        if let Some(ui) = weak.upgrade() {
            let id = (check_state.borrow().data.notes.len() - 1) as i32;
            ui.invoke_preview_image(id, 0);
        }
    });
    let weak = ui.as_weak();
    let check_state = state.clone();
    Timer::single_shot(Duration::from_millis(180), move || {
        if let Some(ui) = weak.upgrade() {
            let result = (|| -> Result<()> {
                if !ui.get_zoom_open() || ui.get_zoom_count() != 1 {
                    return Err("image preview did not open".into());
                }
                snapshot_window(
                    ui.window(),
                    &check_state.borrow().dir.join("image-preview.png"),
                )?;
                let before = ui.get_draft();
                ui.invoke_close_image();
                if ui.get_zoom_open() || ui.get_draft() != before {
                    return Err("image preview changed draft or did not close".into());
                }
                Ok(())
            })();
            let _ = fs::write(
                check_state.borrow().dir.join("image-preview-check.txt"),
                match result {
                    Ok(()) => "PASS: image preview opens, returns and preserves draft".into(),
                    Err(e) => format!("FAIL: {e}"),
                },
            );
        }
    });
    let weak = ui.as_weak();
    let animal = pet.as_weak();
    Timer::single_shot(Duration::from_millis(250), move || {
        if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
            run_completion_check(&ui, &pet, state);
        }
    });
}
fn run_completion_check(ui: &PocketWindow, pet: &PetWindow, state: Rc<RefCell<Store>>) {
    let id = (state.borrow().data.notes.len() - 1) as i32;
    ui.set_completion_request(id);
    let weak = ui.as_weak();
    let state_check = state.clone();
    let prepared = Rc::new(Cell::new(false));
    let prepared_check = prepared.clone();
    // Debug image encoding and the first software frame can exceed 100 ms.
    // Inspect running layers at the same time as the first dust screenshot.
    Timer::single_shot(Duration::from_millis(420), move || {
        if let Some(ui) = weak.upgrade() {
            let s = state_check.borrow();
            prepared_check.set(
                s.snaps
                    .get(&(id as usize))
                    .is_some_and(|v| v.bytes > 0 && v.running),
            );
            if !prepared_check.get() {
                let _ = fs::write(
                    s.dir.join("snap-error.txt"),
                    format!("Missing pixel layers: {}", ui.get_notice()),
                );
            }
        }
    });
    for (delay, name) in [
        (420, "completion-dust.png"),
        (850, "completion-late.png"),
        (1240, "completion-collapse.png"),
    ] {
        let weak = ui.as_weak();
        let out = state.borrow().dir.clone();
        Timer::single_shot(Duration::from_millis(delay), move || {
            if let Some(ui) = weak.upgrade() {
                let _ = snapshot_window(ui.window(), &out.join(name));
            }
        });
    }
    let weak = ui.as_weak();
    let animal = pet.as_weak();
    Timer::single_shot(Duration::from_millis(1600), move || {
        let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
            return;
        };
        let result = (|| -> Result<()> {
            if !prepared.get()
                || !state.borrow().snaps.is_empty()
                || !state.borrow().data.notes[id as usize].done
                || !state.borrow().finishing.is_empty()
            {
                return Err("completion timer failed".into());
            }
            ui.invoke_undo_complete();
            if state.borrow().data.notes[id as usize].done {
                return Err("completion undo failed".into());
            }
            use slint::Model;
            // Reproduce the final card leaving the visible model, then reopen.
            let before = state.borrow().data.clone();
            let height = ui.get_panel_height();
            for note in &mut state.borrow_mut().data.notes {
                note.done = true;
            }
            sync(&ui, &pet, &mut state.borrow_mut());
            let stable = ui.get_panel_height() == height && ui.get_cards().row_count() == 0;
            snapshot_window(ui.window(), &state.borrow().dir.join("all-done.png"))?;
            hide(&ui);
            refresh_and_reveal(&ui, &pet, &state);
            let reopened_stable = ui.get_panel_height() == height;
            state.borrow_mut().data = before;
            sync(&ui, &pet, &mut state.borrow_mut());
            place(&ui, &pet);
            if !stable || !reopened_stable {
                return Err("panel size changed after last completion or reopen".into());
            }
            nudge(&pet, "3 件待办，空了看看".into());
            snapshot_window(pet.window(), &state.borrow().dir.join("attention-pet.png"))?;
            Ok(())
        })();
        let _ = fs::write(
            state.borrow().dir.join("completion-check.txt"),
            match result {
                Ok(()) => "PASS: real pixel layers, timed collapse, image buffer release, undo, stable empty panel, stable reopen and attention rendering".into(),
                Err(e) => format!("FAIL: {e}"),
            },
        );
        hide(&ui);
        start_reminder_check(&ui, &pet, state);
    });
}
fn start_reminder_check(ui: &PocketWindow, pet: &PetWindow, state: Rc<RefCell<Store>>) {
    let out = state.borrow().dir.clone();
    {
        let mut s = state.borrow_mut();
        for note in &mut s.data.notes {
            note.remind_at = None;
        }
        if let Err(e) = s.set_reminder(0, Some(reminders::now() + 1)) {
            let _ = fs::write(out.join("reminder-check.txt"), format!("FAIL: {e}"));
            let _ = slint::quit_event_loop();
            return;
        }
        sync(ui, pet, &mut s);
    }
    let weak = ui.as_weak();
    let animal = pet.as_weak();
    Timer::single_shot(Duration::from_millis(1500), move || {
        let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
            return;
        };
        if pet.get_due_count() != 1 || ui.get_revealed() {
            let _ = fs::write(
                out.join("reminder-check.txt"),
                "FAIL: timer did not notify quietly",
            );
            let _ = slint::quit_event_loop();
            return;
        }
        let _ = snapshot_window(pet.window(), &out.join("reminder-pet.png"));
        ui.set_section(Section::Pending);
        refresh_and_reveal(&ui, &pet, &state);
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        Timer::single_shot(Duration::from_millis(220), move || {
            if let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) {
                let result = (|| -> Result<()> {
                    snapshot_window(ui.window(), &out.join("reminder-tasks.png"))?;
                    ui.invoke_snooze(0);
                    if pet.get_due_count() != 0
                        || state.borrow().data.notes[0].remind_at.unwrap_or(0) <= reminders::now()
                    {
                        return Err("snooze failed".into());
                    }
                    ui.invoke_acknowledge(0);
                    let saved = Store::load(out.clone())?;
                    if saved.data.notes[0].remind_at.is_some() || saved.data.notes[0].done {
                        return Err("acknowledge did not preserve unfinished note".into());
                    }
                    Ok(())
                })();
                let _ = fs::write(
                    out.join("reminder-check.txt"),
                    match result {
                        Ok(()) => "PASS: real timer, quiet badge, snooze, acknowledge persistence"
                            .to_string(),
                        Err(e) => format!("FAIL: {e}"),
                    },
                );
            }
            if let Some(pet) = animal.upgrade() {
                pet.invoke_rail_check();
            }
        });
    });
}
fn start_tray_check(ui: &PocketWindow, pet: &PetWindow, rail: &RailWindow, out: PathBuf) {
    let results = Rc::new(RefCell::new(Vec::<String>::new()));
    for (ms, stage) in [
        (500, 0),
        (750, 1),
        (1050, 2),
        (1350, 3),
        (1650, 4),
        (2000, 5),
        (2400, 6),
    ] {
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        let view = rail.as_weak();
        let results = results.clone();
        let out = out.clone();
        Timer::single_shot(Duration::from_millis(ms), move || {
            let (Some(ui), Some(pet), Some(rail)) =
                (weak.upgrade(), animal.upgrade(), view.upgrade())
            else {
                return;
            };
            let native = |window: &slint::Window, topmost: bool| -> bool {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                window
                    .with_winit_window(|w| {
                        let Ok(handle) = w.window_handle() else {
                            return false;
                        };
                        let RawWindowHandle::Win32(h) = handle.as_raw() else {
                            return false;
                        };
                        unsafe {
                            let hwnd = h.hwnd.get() as HWND;
                            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                            ex & WS_EX_APPWINDOW as isize == 0
                                && !GetWindow(hwnd, GW_OWNER).is_null()
                                && (ex & WS_EX_TOPMOST as isize != 0) == topmost
                        }
                    })
                    .unwrap_or(false)
            };
            match stage {
                0 => {
                    let _ = rail.show();
                    ui.invoke_tray_action(3);
                }
                1 => {
                    let ok = !pet.get_topmost()
                        && !ui.get_topmost()
                        && !rail.get_topmost()
                        && native(pet.window(), false)
                        && native(ui.window(), false)
                        && native(rail.window(), false)
                        && tray::Preferences::load(&out).is_ok_and(|p| !p.topmost);
                    results
                        .borrow_mut()
                        .push(format!("topmost-off-and-persisted={ok}"));
                    ui.invoke_tray_action(3);
                }
                2 => {
                    let ok = pet.get_topmost()
                        && ui.get_topmost()
                        && rail.get_topmost()
                        && native(pet.window(), true)
                        && native(ui.window(), true)
                        && native(rail.window(), true);
                    results
                        .borrow_mut()
                        .push(format!("topmost-on-all-windows={ok}"));
                    ui.invoke_tray_action(1);
                }
                3 => {
                    let ok = pet.get_desktop_hidden()
                        && !ui.get_revealed()
                        && pet
                            .window()
                            .with_winit_window(|w| w.is_visible() == Some(false))
                            .unwrap_or(false)
                        && rail
                            .window()
                            .with_winit_window(|w| w.is_visible() == Some(false))
                            .unwrap_or(false);
                    results.borrow_mut().push(format!("hide-closes-all={ok}"));
                    ui.invoke_tray_action(0);
                }
                4 => {
                    let ok = !pet.get_desktop_hidden()
                        && !ui.get_revealed()
                        && pet
                            .window()
                            .with_winit_window(|w| w.is_visible() == Some(true))
                            .unwrap_or(false);
                    results.borrow_mut().push(format!("restore-pet-only={ok}"));
                    ui.invoke_tray_action(2);
                }
                5 => {
                    results.borrow_mut().push(format!(
                        "record-opens-panel={}",
                        ui.get_revealed() && !pet.get_desktop_hidden()
                    ));
                }
                _ => {
                    let all = results.borrow().iter().all(|r| r.ends_with("=true"));
                    let _ = fs::write(
                        out.join("tray-check.txt"),
                        format!(
                            "{}\n{}\n",
                            if all { "PASS" } else { "FAIL" },
                            results.borrow().join("\n")
                        ),
                    );
                    ui.invoke_quit();
                }
            }
        });
    }
}
fn main() {
    if let Err(e) = run() {
        if std::env::args().any(|a| a == "--snapshot" || a == "--benchmark") {
            eprintln!("检查失败：{e}");
            std::process::exit(1);
        }
        let msg: Vec<u16> = format!("口袋启动失败：{e}")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                msg.as_ptr(),
                msg.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}
