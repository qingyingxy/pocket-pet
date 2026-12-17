//! Panel navigation, filtering and the independent editor for existing records.
use super::*;
use slint::Model;

pub(super) fn refresh_clock(ui: &PocketWindow) {
    ui.set_later_label(
        if chrono::Local::now().time() < chrono::NaiveTime::from_hms_opt(21, 0, 0).unwrap() {
            "今晚 21:00"
        } else {
            "明早 9:00"
        }
        .into(),
    );
}

pub(super) fn reset_detail(ui: &PocketWindow) {
    ui.invoke_close_menus();
    ui.set_editing_id(-1);
    ui.set_expanded_id(-1);
    ui.set_edit_dirty(false);
    ui.set_record_menu(-1);
    ui.set_reminder_id(-1);
}

pub(super) fn leave_search(ui: &PocketWindow) {
    ui.set_searching(false);
    ui.set_search_text("".into());
    ui.set_result_index(0);
}

// A failed write leaves the editor and its unsaved text intact. All structural
// changes go through this guard before indices or focus can change.
pub(super) fn commit_editor(ui: &PocketWindow, s: &mut Store) -> bool {
    if !ui.get_edit_dirty() {
        return true;
    }
    let index = ui.get_editing_id() as usize;
    let Some(note) = s.data.notes.get(index) else {
        report(ui, "找不到正在编辑的记录");
        return false;
    };
    let text = ui.get_edit_body();
    if text.trim().is_empty() && note.images.is_empty() && note.files.is_empty() {
        ui.set_notice("内容为空，请输入文字或还原修改".into());
        return false;
    }
    if text.as_str() != note.text {
        if let Err(e) = s.update_record(index, |n| n.text = text.into()) {
            report(ui, e);
            return false;
        }
        // Navigation can commit before the debounce fires, without a full sync.
        ui.invoke_summary_saved(index as i32, s.data.notes[index].summary().into());
    }
    ui.set_edit_dirty(false);
    ui.set_notice("修改已保存".into());
    true
}

pub(super) fn save_inputs(ui: &PocketWindow, s: &mut Store) -> bool {
    if !commit_editor(ui, s) {
        return false;
    }
    if let Err(error) = s.flush_input() {
        report(ui, error);
        return false;
    }
    true
}

fn save_reminder(
    ui: &PocketWindow,
    pet: &PetWindow,
    s: &mut Store,
    id: i32,
    at: Option<u64>,
) -> Result<()> {
    if id == -1 {
        let before = s.buffer.remind_at;
        s.buffer.remind_at = at;
        if let Err(error) = s.flush_input() {
            s.buffer.remind_at = before;
            return Err(error);
        }
    } else {
        s.set_reminder(id as usize, at)?;
    }
    ui.set_reminder_id(-1);
    ui.invoke_close_menus();
    if ui.get_section() == Section::Reminders && !ui.get_searching() && at.is_none() && id >= 0 {
        reset_detail(ui);
        ui.invoke_focus_active();
    }
    sync(ui, pet, s);
    Ok(())
}

pub(super) fn install_reminders(ui: &PocketWindow, pet: &PetWindow, store: &Rc<RefCell<Store>>) {
    let state = store.clone();
    let weak = ui.as_weak();
    let animal = pet.as_weak();
    let apply = move |id: i32, preset: i32, message: &str| {
        let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
            return;
        };
        let mut s = state.borrow_mut();
        if id >= 0 && !commit_editor(&ui, &mut s) {
            return;
        }
        let at = match preset {
            0 => None,
            1 => Some(reminders::now() + reminders::HALF_HOUR),
            2 => match reminders::later_today(chrono::Local::now()) {
                Some(at) => Some(at),
                None => {
                    ui.set_notice("无法计算提醒时间".into());
                    return;
                }
            },
            _ => return,
        };
        match save_reminder(&ui, &pet, &mut s, id, at) {
            Ok(()) => ui.set_notice(message.into()),
            Err(e) => {
                ui.invoke_close_menus();
                report(&ui, e);
            }
        }
    };
    let draft = apply.clone();
    ui.on_choose_reminder(move |preset| {
        draft(
            -1,
            preset,
            if preset == 0 {
                "已取消提醒"
            } else {
                "收下后将按时提醒"
            },
        )
    });
    let inline = apply.clone();
    ui.on_inline_reminder(move |id, preset| {
        inline(
            id,
            preset,
            if preset == 0 {
                "已取消提醒"
            } else {
                "提醒已更新"
            },
        )
    });
    let snooze = apply.clone();
    ui.on_snooze(move |id| snooze(id, 1, "30 分钟后再提醒"));
    ui.on_acknowledge(move |id| apply(id, 0, "已取消提醒，事项仍保留在待办中"));

    let weak = ui.as_weak();
    let state = store.clone();
    ui.on_custom_reminder(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        let mut s = state.borrow_mut();
        if !commit_editor(&ui, &mut s) {
            return;
        }
        let Some(note) = (if id == -1 {
            Some(&s.buffer)
        } else {
            s.data.notes.get(id as usize)
        }) else {
            return;
        };
        let now = chrono::Local::now();
        let chosen = note
            .remind_at
            .and_then(|at| i64::try_from(at).ok())
            .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
            .map(|dt| dt.with_timezone(&chrono::Local))
            .filter(|dt| *dt > now)
            .unwrap_or_else(|| now + chrono::Duration::minutes(30));
        ui.set_custom_date(chosen.format("%Y-%m-%d").to_string().into());
        ui.set_custom_time(chosen.format("%H:%M").to_string().into());
        ui.set_custom_error("".into());
        ui.set_custom_id(id);
        ui.set_reminder_options(false);
        ui.set_custom_open(true);
    });
    let weak = ui.as_weak();
    ui.on_day_choice(move |days| {
        let Some(ui) = weak.upgrade() else { return };
        let date = chrono::Local::now().date_naive() + chrono::Days::new(days.clamp(0, 7) as u64);
        ui.set_custom_date(date.format("%Y-%m-%d").to_string().into());
        ui.set_custom_error("".into());
    });
    let weak = ui.as_weak();
    let animal = pet.as_weak();
    let state = store.clone();
    ui.on_apply_custom(move || {
        let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
            return;
        };
        if !ui.get_custom_open() {
            return;
        }
        let at = match reminders::custom_time(
            &ui.get_custom_date(),
            &ui.get_custom_time(),
            reminders::now(),
        ) {
            Ok(at) => at,
            Err(reason) => {
                ui.set_custom_error(reason.into());
                return;
            }
        };
        let id = ui.get_custom_id();
        match save_reminder(&ui, &pet, &mut state.borrow_mut(), id, Some(at)) {
            Ok(()) => ui.set_notice(
                if id < 0 {
                    "收下后将按时提醒"
                } else {
                    "提醒已更新"
                }
                .into(),
            ),
            Err(e) => ui.set_custom_error(format!("未保存：{e}").into()),
        }
    });
}

fn refresh_results(ui: &PocketWindow, s: &mut Store) {
    refresh_cards(ui, s, &card_previews(ui), reminders::now());
    ui.set_result_index(0);
    ui.set_task_scroll_offset(0.);
}

pub(super) fn install(
    ui: &PocketWindow,
    pet: &PetWindow,
    store: &Rc<RefCell<Store>>,
    preferences: &Rc<RefCell<tray::Preferences>>,
) {
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        let timer = Timer::default();
        ui.on_inline_text(move |id, text| {
            let Some(ui) = weak.upgrade() else { return };
            if id != ui.get_editing_id() || id != ui.get_expanded_id() {
                return;
            }
            ui.set_edit_body(text);
            ui.set_edit_dirty(true);
            let weak = weak.clone();
            let animal = animal.clone();
            let state = state.clone();
            timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(600),
                move || {
                    let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                        return;
                    };
                    if id != ui.get_editing_id() || !ui.get_edit_dirty() {
                        return;
                    }
                    let mut s = state.borrow_mut();
                    if commit_editor(&ui, &mut s) {
                        sync(&ui, &pet, &mut s);
                    }
                },
            );
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        ui.on_finish_edit(move || {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return;
            };
            let mut s = state.borrow_mut();
            if !commit_editor(&ui, &mut s) {
                return;
            }
            ui.set_editing_id(-1);
            sync(&ui, &pet, &mut s);
            if !ui.get_cards().iter().any(|c| c.id == ui.get_expanded_id()) {
                reset_detail(&ui);
            }
            ui.invoke_focus_active();
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        ui.on_revert_edit(move || {
            let Some(ui) = weak.upgrade() else { return };
            if let Some(note) = state.borrow().data.notes.get(ui.get_editing_id() as usize) {
                ui.set_edit_body(note.text.as_str().into());
                ui.set_edit_dirty(false);
                ui.set_notice("已还原到上次保存的内容".into());
            }
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let animal = pet.as_weak();
        ui.on_edit(move |id| {
            let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
                return;
            };
            let mut s = state.borrow_mut();
            if s.finishing.contains_key(&(id as usize)) || !commit_editor(&ui, &mut s) {
                return;
            }
            let Some(note) = s.data.notes.get(id as usize) else {
                return;
            };
            let collapse = ui.get_expanded_id() == id;
            reset_detail(&ui);
            if ui.get_searching() {
                if let Some(row) = ui.get_cards().iter().position(|c| c.id == id) {
                    ui.set_result_index(row as i32);
                }
            }
            if !collapse {
                ui.set_edit_body(note.text.as_str().into());
                ui.set_detail_time(added_time::exact(note.created_at).into());
                ui.set_expanded_id(id);
                if s.undo
                    .as_ref()
                    .is_some_and(|undo| undo.index == id as usize)
                {
                    s.undo = None;
                    pet.set_can_undo(false);
                    pet.set_toast("".into());
                }
            }
            sync(&ui, &pet, &mut s);
            ui.invoke_focus_active();
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        let settings = preferences.clone();
        ui.on_select_section(move |section| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            if !commit_editor(&ui, &mut s) {
                return;
            }
            reset_detail(&ui);
            leave_search(&ui);
            ui.set_section(section);
            let mut next = settings.borrow().clone();
            if next.show_done != (section == Section::Completed) {
                next.show_done = section == Section::Completed;
                match next.save(&s.dir) {
                    Ok(()) => *settings.borrow_mut() = next,
                    Err(e) => report(&ui, e),
                }
            }
            refresh_results(&ui, &mut s);
            ui.invoke_focus_active();
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        ui.on_search_mode(move |open| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            if !commit_editor(&ui, &mut s) {
                return;
            }
            reset_detail(&ui);
            ui.invoke_close_menus();
            if open {
                ui.set_searching(true);
            } else {
                leave_search(&ui);
            }
            refresh_results(&ui, &mut s);
            ui.invoke_focus_active();
        });
    }
    {
        let state = store.clone();
        let weak = ui.as_weak();
        ui.on_filter_results(move |query| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            if !commit_editor(&ui, &mut s) {
                return;
            }
            reset_detail(&ui);
            ui.set_search_text(query);
            refresh_results(&ui, &mut s);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_open_result(move || {
            let Some(ui) = weak.upgrade() else { return };
            let row = ui.get_result_index() as usize;
            if let Some(result) = ui.get_cards().row_data(row) {
                if result.dissolving {
                    return;
                }
                if ui.get_expanded_id() == result.id {
                    ui.set_editing_id(result.id);
                } else {
                    ui.invoke_edit(result.id);
                }
            }
        });
    }
}
