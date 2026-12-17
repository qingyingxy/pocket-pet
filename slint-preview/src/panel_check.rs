//! Isolated keyboard, pointer, filter and write-failure regression flow.
use super::*;
use slint::{
    platform::{Key, PointerEventButton, WindowEvent},
    LogicalPosition, Model, SharedString,
};

fn press(ui: &PocketWindow, text: impl Into<SharedString>) {
    let text = text.into();
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
}
fn control(ui: &PocketWindow, text: impl Into<SharedString>) {
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    press(ui, text);
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
}
fn click(ui: &PocketWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        ui.window().dispatch_event(event);
    }
}
fn ensure(ok: bool, reason: &str) -> Result<()> {
    if !ok {
        return Err(reason.to_owned().into());
    }
    Ok(())
}

pub(super) fn start(
    ui: &PocketWindow,
    pet: &PetWindow,
    rail: &RailWindow,
    store: Rc<RefCell<Store>>,
) {
    let weak = ui.as_weak();
    let animal = pet.as_weak();
    let side = rail.as_weak();
    let dir = store.borrow().dir.clone();
    slint::Timer::single_shot(Duration::from_millis(400), move || {
        let (Some(ui), Some(pet), Some(rail)) = (weak.upgrade(), animal.upgrade(), side.upgrade())
        else {
            return;
        };
        if let Err(e) = exercise(&ui, &pet, &rail, &store, &dir) {
            let _ = snapshot_window(ui.window(), &dir.join("failed-panel.png"));
            let _ = fs::write(dir.join("panel-check.txt"), format!("FAIL: {e}"));
            let _ = slint::quit_event_loop();
            return;
        }
        // The layout changes in response to the keyboard selection on the next frame.
        Timer::single_shot(Duration::from_millis(250), move || {
            if let Err(e) = check_long_search(&ui, &pet, &rail, &store, &dir) {
                let _ = snapshot_window(ui.window(), &dir.join("failed-panel.png"));
                let _ = fs::write(dir.join("panel-check.txt"), format!("FAIL: {e}"));
                let _ = slint::quit_event_loop();
                return;
            }
            check_rail_detail(ui, dir);
        });
    });
}

fn check_rail_detail(ui: PocketWindow, dir: PathBuf) {
    Timer::single_shot(Duration::from_millis(500), move || {
        let result = (|| -> Result<()> {
            snapshot_window(ui.window(), &dir.join("rail-detail.png"))?;
            ensure(
                ui.get_expanded_id() == 0 && ui.get_task_scroll_offset() < -400.,
                "the side-rail detail remained below the viewport",
            )?;
            let last = ui.get_list_bottom() - 48.;
            click(&ui, 132., last);
            ensure(
                ui.get_editing_id() == 0,
                "the scrolled-to detail was not interactive",
            )?;
            press(&ui, "追加");
            Ok(())
        })();
        if let Err(e) = result {
            let _ = fs::write(dir.join("panel-check.txt"), format!("FAIL: {e}"));
            let _ = slint::quit_event_loop();
            return;
        }
        Timer::single_shot(Duration::from_millis(800), move || {
            let result = (|| -> Result<()> {
                let saved = Store::load(dir.clone())?;
                ensure(
                    !ui.get_edit_dirty() && saved.data.notes[0].text.contains("追加"),
                    "debounced editor did not save",
                )?;
                ensure(
                    !ui.window()
                        .with_winit_window(|w| w.has_focus())
                        .unwrap_or(false),
                    "reopening a preview took native keyboard focus",
                )?;
                ui.invoke_dismiss();
                ensure(
                    !ui.get_revealed() && saved.data.draft.text == ui.get_draft().as_str(),
                    "dismiss changed the independent draft",
                )?;
                Ok(())
            })();
            let _ = fs::write(dir.join("panel-check.txt"), match result {
                    Ok(()) => "PASS: non-activating preview, compact composer, pointer save/complete/undo, list switcher, keyboard result selection and editing, search/escape, filename and Chinese queries, draft, custom reminders, mixed attachments, image navigation, menu clicks, inline autosave, rollback and retry, drag persistence, scrolled rail detail".into(),
                    Err(e) => format!("FAIL: {e}"),
                });
            let _ = slint::quit_event_loop();
        });
    });
}

fn exercise(
    ui: &PocketWindow,
    pet: &PetWindow,
    rail: &RailWindow,
    store: &Rc<RefCell<Store>>,
    dir: &Path,
) -> Result<()> {
    ensure(
        !ui.window()
            .with_winit_window(|w| w.has_focus())
            .unwrap_or(false),
        "preview panel took native keyboard focus",
    )?;
    let draft = ui.get_draft();
    let snapshot = |name: &str| snapshot_window(ui.window(), &dir.join(name));
    {
        let mut s = store.borrow_mut();
        let image = image::RgbaImage::from_pixel(32, 20, image::Rgba([100, 165, 132, 255]));
        image.save(dir.join("images/card-a.png"))?;
        image.save(dir.join("images/card-b.png"))?;
        s.data.notes.push(Note {
            images: vec!["card-a.png".into(), "card-b.png".into()],
            text: "核对登录接口的 API 文档".into(),
            created_at: Some(reminders::now() - 86_400),
            files: vec![Attachment {
                name: "接口设计.pdf".into(),
                path: "demo/copy.pdf".into(),
            }],
            done: true,
            ..Note::default()
        });
        s.flush()?;
        sync(ui, pet, &mut s);
    }
    let ids = || ui.get_cards().iter().map(|c| c.id).collect::<Vec<_>>();
    ensure(
        ui.get_draft_active() && ids() == [2, 1, 0],
        "initial focus or ordering",
    )?;
    let full_top = ui.get_list_top();
    control(ui, "a");
    press(ui, Key::Backspace);
    snapshot("overview.png")?;
    let compact_top = ui.get_list_top();
    ensure(
        ui.get_draft().is_empty() && !ui.get_can_save() && compact_top < full_top,
        "clearing text did not restore the compact composer",
    )?;
    press(ui, "买牛奶");
    snapshot("quick-note.png")?;
    ensure(
        ui.get_can_save() && ui.get_list_top() == compact_top,
        "a short note should enable saving without shifting the list",
    )?;
    control(ui, "a");
    press(
        ui,
        "一、整理会议记录\n二、核对测试结果\n三、约下次评审时间\n四、发给参会同事\n五、归档",
    );
    snapshot("long-draft.png")?;
    ensure(
        ui.get_list_top() > full_top && ui.get_list_top() <= compact_top + 45.,
        "the long draft should scroll after three lines",
    )?;
    control(ui, "a");
    press(ui, draft.clone());
    ensure(
        ui.get_draft() == draft,
        "draft after compact composer check",
    )?;
    click(ui, 65., 40.);
    ensure(ui.get_lists_open(), "list title did not open switcher")?;
    snapshot("list-switcher.png")?;
    click(ui, 90., 120.);
    ensure(
        !ui.get_lists_open() && ids() == [2] && ui.get_draft() == draft,
        "reminders selection or draft changed",
    )?;
    click(ui, 65., 40.);
    click(ui, 90., 156.);
    ensure(ids() == [3] && !ui.get_lists_open(), "completed list click")?;
    click(ui, 65., 40.);
    click(ui, 90., 84.);
    ensure(
        ids() == [2, 1, 0] && ui.get_draft() == draft,
        "pending list click",
    )?;
    click(ui, 65., 40.);
    press(ui, Key::Escape);
    ensure(
        !ui.get_lists_open() && ui.get_revealed(),
        "Escape on list switcher",
    )?;
    click(ui, 294., 40.);
    ensure(ui.get_search_active(), "search button")?;
    click(ui, 350., 47.);
    ensure(
        !ui.get_searching() && ui.get_draft_active(),
        "cancel search button",
    )?;
    control(ui, "f");
    ensure(
        ui.get_searching() && ui.get_search_active(),
        "Ctrl+F did not focus search",
    )?;
    press(ui, "登录");
    ensure(
        ids() == [1, 3] && ui.get_draft() == draft,
        "search missed completed records or changed draft",
    )?;
    snapshot("search.png")?;
    press(ui, Key::UpArrow);
    ensure(ui.get_result_index() == 0, "arrow moved above first result")?;
    press(ui, Key::DownArrow);
    press(ui, Key::DownArrow);
    ensure(
        ui.get_result_index() == 1 && ui.get_search_active(),
        "arrow did not select the second result",
    )?;
    press(ui, Key::Return);
    ensure(ui.get_expanded_id() == 3, "wrong search result opened")?;
    press(ui, Key::Return);
    let _ = ui.window().take_snapshot()?;
    ensure(ui.get_editing_id() == 3, "second Enter did not edit")?;
    press(ui, Key::Escape);
    press(ui, Key::UpArrow);
    ensure(
        ui.get_result_index() == 0 && ui.get_expanded_id() < 0 && ui.get_draft() == draft,
        "arrow from detail changed draft or failed to return to results",
    )?;
    press(ui, Key::DownArrow);
    press(ui, " API pdf");
    ensure(
        ids() == [3] && ui.get_result_index() == 0,
        "multi-word search did not reset selection and match file name",
    )?;
    press(ui, Key::Return);
    ensure(
        ui.get_expanded_id() == 3,
        "Enter did not open the first result",
    )?;
    snapshot("file-result.png")?;
    ui.invoke_manage_attachments(3);
    ensure(
        ui.get_attachment_items().row_count() == 3,
        "mixed attachments not available",
    )?;
    snapshot("attachments.png")?;
    ui.invoke_preview_image(3, 0);
    let _ = ui.window().take_snapshot()?;
    press(ui, Key::RightArrow);
    ensure(
        ui.get_zoom_open() && ui.get_zoom_index() == 1,
        "right arrow did not advance the preview",
    )?;
    press(ui, Key::Escape);
    ensure(
        !ui.get_zoom_open() && ui.get_attachments_open(),
        "preview did not return to attachments",
    )?;
    ui.invoke_detach(true, 0);
    ensure(
        ui.get_attachment_items().row_count() == 2
            && store.borrow().data.notes[3].images == ["card-b.png"]
            && dir.join("images/card-a.png").exists(),
        "removal changed a different attachment or deleted a copy",
    )?;
    press(ui, Key::Escape);
    press(ui, Key::Escape);
    ensure(
        ui.get_expanded_id() < 0 && ui.get_searching(),
        "Esc should close detail first",
    )?;
    press(ui, "zzz");
    press(ui, Key::DownArrow);
    press(ui, Key::Return);
    ensure(ids().is_empty(), "unmatched search not empty")?;
    snapshot("no-results.png")?;
    press(ui, Key::Escape);
    ensure(
        !ui.get_searching() && ui.get_draft_active() && ui.get_draft() == draft,
        "Esc should return to draft",
    )?;
    control(ui, "3");
    ensure(ids() == [3], "completed section leaked pending records")?;
    snapshot("completed.png")?;
    control(ui, "2");
    ensure(ids() == [2], "reminders section did not filter")?;
    control(ui, "1");
    ensure(ids() == [2, 1, 0], "pending section did not restore")?;
    let composer_bottom = ui.get_list_top() - 8.;
    click(ui, 289., (66. + composer_bottom) / 2.);
    ensure(
        ui.get_reminder_options(),
        "draft reminder button did not open",
    )?;
    snapshot("draft-reminders.png")?;
    click(ui, 254., composer_bottom + 27.);
    ensure(
        ui.get_has_draft_reminder() && !ui.get_reminder_options(),
        "30 minute draft reminder not set",
    )?;
    ui.invoke_choose_reminder(0);
    ui.invoke_custom_reminder(-1);
    ui.set_custom_time("25:61".into());
    ui.invoke_apply_custom();
    ensure(
        ui.get_custom_open() && !ui.get_custom_error().is_empty() && !ui.get_has_draft_reminder(),
        "invalid time changed reminder",
    )?;
    ui.invoke_day_choice(1);
    ui.set_custom_time("09:30".into());
    snapshot("custom-reminder.png")?;
    press(ui, Key::Return);
    ensure(
        !ui.get_custom_open()
            && ui.get_has_draft_reminder()
            && ui.get_draft_active()
            && ui.get_reminder_label().contains("明天 09:30"),
        "custom reminder did not save",
    )?;
    ui.invoke_choose_reminder(0);
    click(ui, 328., 40.);
    ensure(ui.get_menu_open(), "panel menu pointer hit failed")?;
    snapshot("panel-menu.png")?;
    press(ui, Key::Escape);
    ensure(
        !ui.get_menu_open() && ui.get_revealed(),
        "menu Esc hid panel",
    )?;
    click(ui, 328., 40.);
    click(ui, 255., 156.);
    ensure(ui.get_shortcuts_open(), "shortcut help did not open")?;
    snapshot("shortcuts.png")?;
    press(ui, Key::Escape);
    let top = ui.get_list_top();
    click(ui, 352., top + 24.);
    ensure(ui.get_record_menu() == 2, "card menu pointer hit failed")?;
    snapshot("card-menu.png")?;
    click(ui, 305., ui.get_record_menu_y() + 35.);
    ensure(ui.get_editing_id() == 2, "card menu did not open editor")?;
    let _ = ui.window().take_snapshot()?;
    press(ui, "先");
    ensure(ui.get_edit_dirty(), "inline input not received")?;
    let blocker = dir.join("state.tmp");
    fs::create_dir(&blocker)?;
    control(ui, "3");
    let held = ui.get_edit_dirty()
        && ui.get_editing_id() == 2
        && ui.get_edit_body().contains('先')
        && ui.get_section() == Section::Pending
        && !store.borrow().data.notes[2].text.contains('先');
    fs::remove_dir(blocker)?;
    ensure(held, "save failure discarded input or changed section")?;
    control(ui, Key::Return);
    ensure(
        !ui.get_edit_dirty()
            && Store::load(dir.to_owned())?.data.notes[2]
                .text
                .contains('先'),
        "edit retry failed",
    )?;
    ensure(
        rail.get_entries()
            .iter()
            .any(|c| c.id == 2 && c.body.contains('先')),
        "side rail text did not refresh",
    )?;
    control(ui, "n");
    ensure(
        ui.get_draft_active() && ui.get_draft() == draft,
        "Ctrl+N did not restore the draft",
    )?;
    // Exercise the three primary actions by pointer, independent of shortcuts.
    control(ui, "a");
    press(ui, "买牛奶");
    let _ = ui.window().take_snapshot()?;
    let index = store.borrow().data.notes.len();
    click(ui, 344., 89.);
    ensure(
        ui.get_draft().is_empty()
            && ui.get_draft_active()
            && Store::load(dir.to_owned())?
                .data
                .notes
                .get(index)
                .is_some_and(|n| n.text == "买牛奶"),
        "clicking the compact save button did not write the note",
    )?;
    let _ = ui.window().take_snapshot()?;
    ensure(ids().first() == Some(&(index as i32)), "new note not first")?;
    click(ui, 45., ui.get_list_top() + 23.);
    ensure(
        ui.get_completion_undo() && store.borrow().data.notes[index].done,
        "completion circle missed the new note",
    )?;
    let _ = ui.window().take_snapshot()?;
    click(ui, 331., ui.get_panel_height() - 36.);
    ensure(
        !ui.get_completion_undo() && !Store::load(dir.to_owned())?.data.notes[index].done,
        "undo did not restore the completed note",
    )?;
    press(ui, draft.clone());
    ensure(
        ui.get_draft() == draft,
        "focus lost after completion and undo",
    )?;
    {
        let mut s = store.borrow_mut();
        for i in 0..40 {
            s.data.notes.push(Note {
                text: format!("整理第 {i} 次会议的记录"),
                ..Note::default()
            });
        }
        s.flush()?;
        sync(ui, pet, &mut s);
    }
    let _ = ui.window().take_snapshot()?;
    control(ui, "f");
    press(ui, "会议");
    for _ in 0..18 {
        press(ui, Key::DownArrow);
    }
    ensure(
        ui.get_result_index() == 18,
        "keyboard selection in a long list failed",
    )
}

fn check_long_search(
    ui: &PocketWindow,
    pet: &PetWindow,
    rail: &RailWindow,
    store: &Rc<RefCell<Store>>,
    dir: &Path,
) -> Result<()> {
    snapshot_window(ui.window(), &dir.join("search-scroll.png"))?;
    ensure(
        ui.get_task_scroll_offset() < -400.,
        "selected search result remained outside the viewport",
    )?;
    let selected = ui
        .get_cards()
        .row_data(18)
        .ok_or("missing selected row")?
        .id;
    {
        let mut s = store.borrow_mut();
        s.capture_note(Note {
            text: "另一场会议".into(),
            ..Note::default()
        })?;
        sync(ui, pet, &mut s);
    }
    press(ui, Key::Return);
    ensure(
        ui.get_result_index() == 19 && ui.get_expanded_id() == selected,
        "a quick capture redirected Enter to a different result",
    )?;
    press(ui, Key::Escape);
    press(ui, Key::Escape);
    ui.invoke_dismiss();
    pet.invoke_drag(-38., -20.);
    pet.invoke_drag_finished();
    let pos = pet.window().position();
    ensure(
        tray::Preferences::load(dir)?.pet_position == Some([pos.x, pos.y]),
        "drag position was not persisted",
    )?;
    rail.invoke_detail(0);
    Ok(())
}
