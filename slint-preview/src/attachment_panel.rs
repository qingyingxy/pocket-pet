//! Per-attachment actions are index-based inside a single, stable note. Removing
//! a reference never unlinks the original file or the app's backup copy.
use super::*;

fn note(store: &Store, id: i32) -> Option<&Note> {
    if id == -1 {
        Some(&store.buffer)
    } else {
        store.data.notes.get(id as usize)
    }
}

fn items(note: &Note) -> Vec<AttachmentItem> {
    note.images
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let name = attachments::image_name(path)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("图片 {}", i + 1));
            AttachmentItem {
                label: name.into(),
                is_image: true,
                index: i as i32,
            }
        })
        .chain(
            note.files
                .iter()
                .enumerate()
                .map(|(i, file)| AttachmentItem {
                    label: file.name.as_str().into(),
                    is_image: false,
                    index: i as i32,
                }),
        )
        .collect()
}

pub(super) fn remove(store: &mut Store, id: i32, image: bool, index: usize) -> Result<()> {
    let mut next = note(store, id).ok_or("找不到这条记录")?.clone();
    if image && index < next.images.len() {
        next.images.remove(index);
    } else if !image && index < next.files.len() {
        next.files.remove(index);
    } else {
        return Err("找不到这个附件".into());
    }
    if id == -1 {
        let old = std::mem::replace(&mut store.buffer, next);
        if let Err(e) = store.flush_input() {
            store.buffer = old;
            return Err(e);
        }
        Ok(())
    } else if !next.has_content() {
        Err("这是记录中唯一的内容，请先添加文字或删除整条记录".into())
    } else {
        store.update_record(id as usize, |n| *n = next)
    }
}

fn show_folder(store: &Store, id: i32, index: usize) -> Result<()> {
    let file = note(store, id)
        .and_then(|n| n.files.get(index))
        .ok_or("找不到这个文件")?;
    let target =
        attachments::resolve(&store.dir, "files", &file.path).ok_or("附件副本不存在或路径无效")?;
    let folder = target.parent().ok_or("附件目录不可用")?;
    let text: Vec<u16> = folder.as_os_str().encode_wide().chain(Some(0)).collect();
    use windows::{
        core::{w, PCWSTR},
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(text.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err("无法打开附件文件夹".into());
    }
    Ok(())
}

pub(super) fn install(ui: &PocketWindow, pet: &PetWindow, store: &Rc<RefCell<Store>>) {
    let weak = ui.as_weak();
    let state = store.clone();
    ui.on_manage_attachments(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        let mut s = state.borrow_mut();
        if !panel::commit_editor(&ui, &mut s) {
            return;
        }
        if let Some(note) = note(&s, id) {
            ui.set_attachment_items(ModelRc::new(VecModel::from(items(note))));
            ui.set_attachment_message("".into());
            ui.set_attachment_target(id);
            ui.set_confirm_attachment(-1);
            ui.set_attachments_open(true);
        }
    });
    let weak = ui.as_weak();
    let state = store.clone();
    ui.on_show_files(move |id, index| {
        let Some(ui) = weak.upgrade() else { return };
        if let Err(e) = show_folder(&state.borrow(), id, index as usize) {
            if ui.get_attachments_open() {
                ui.set_attachment_message(e.to_string().into());
            } else {
                ui.set_notice(e.to_string().into());
            }
        }
    });
    let weak = ui.as_weak();
    let animal = pet.as_weak();
    let state = store.clone();
    ui.on_detach(move |image, index| {
        let (Some(ui), Some(pet)) = (weak.upgrade(), animal.upgrade()) else {
            return;
        };
        if !ui.get_attachments_open() {
            return;
        }
        let id = ui.get_attachment_target();
        let mut s = state.borrow_mut();
        match remove(&mut s, id, image, index as usize) {
            Ok(()) => {
                ui.set_confirm_attachment(-1);
                ui.set_attachment_message("".into());
                let entries = note(&s, id).map(items).unwrap_or_default();
                if entries.is_empty() {
                    ui.invoke_close_menus();
                }
                ui.set_attachment_items(ModelRc::new(VecModel::from(entries)));
                sync(&ui, &pet, &mut s);
                ui.set_notice("已从记录中移除附件".into());
            }
            Err(error) => ui.set_attachment_message(error.to_string().into()),
        }
    });
}
