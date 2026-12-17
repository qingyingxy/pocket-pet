//! Work-area coordinates are physical pixels. Secondary displays can have
//! negative origins. Never assume the primary screen starts at the nearest edge.
use super::*;

fn work_area(p: PhysicalPosition) -> Option<RECT> {
    unsafe {
        let mut m: MONITORINFO = std::mem::zeroed();
        m.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let monitor = MonitorFromPoint(POINT { x: p.x, y: p.y }, MONITOR_DEFAULTTONEAREST);
        (GetMonitorInfoW(monitor, &mut m) != 0).then_some(m.rcWork)
    }
}

fn fit(work: RECT, p: PhysicalPosition, width: i32, height: i32) -> PhysicalPosition {
    PhysicalPosition::new(
        p.x.clamp(work.left, (work.right - width).max(work.left)),
        p.y.clamp(work.top, (work.bottom - height).max(work.top)),
    )
}

pub(super) fn place_at_startup(ui: &PocketWindow, pet: &PetWindow, saved: Option<[i32; 2]>) {
    let p = saved
        .map(|[x, y]| PhysicalPosition::new(x, y))
        .unwrap_or_else(|| pet.window().position());
    let Some(work) = work_area(p) else { return };
    let scale = pet.window().scale_factor();
    let (width, height) = (
        pet.window().size().width as i32,
        pet.window().size().height as i32,
    );
    let margin = (32. * scale).round() as i32;
    let overhang = (((ui.get_panel_width() * scale).round() as i32 - width) / 2).max(0);
    let target = if saved.is_some() {
        p
    } else {
        PhysicalPosition::new(
            work.right - width - margin - overhang,
            work.bottom - height - margin,
        )
    };
    pet.window().set_position(fit(work, target, width, height));
}

pub(super) fn restore_pet_position(pet: &PetWindow) {
    let p = pet.window().position();
    let size = pet.window().size();
    let center = PhysicalPosition::new(p.x + size.width as i32 / 2, p.y + size.height as i32 / 2);
    if let Some(work) = work_area(center) {
        let next = fit(work, p, size.width as i32, size.height as i32);
        if p != next {
            pet.window().set_position(next);
        }
    }
    pet.invoke_rail_place();
}

fn panel_position(work: RECT, pet: RECT, width: i32, height: i32, gap: i32) -> PhysicalPosition {
    let center_x = (pet.left + pet.right - width) / 2;
    let center_y = (pet.top + pet.bottom - height) / 2;
    let pos = if pet.top - gap - height >= work.top {
        PhysicalPosition::new(center_x, pet.top - gap - height)
    } else if pet.bottom + gap + height <= work.bottom {
        PhysicalPosition::new(center_x, pet.bottom + gap)
    } else if pet.left - gap - width >= work.left {
        PhysicalPosition::new(pet.left - gap - width, center_y)
    } else if pet.right + gap + width <= work.right {
        PhysicalPosition::new(pet.right + gap, center_y)
    } else {
        PhysicalPosition::new(center_x, center_y)
    };
    fit(work, pos, width, height)
}

pub(super) fn place(ui: &PocketWindow, pet: &PetWindow) {
    let p = pet.window().position();
    let scale = pet.window().scale_factor();
    let size = pet.window().size();
    let center = PhysicalPosition::new(p.x + size.width as i32 / 2, p.y + size.height as i32 / 2);
    let Some(work) = work_area(center) else {
        return;
    };
    let pet_bounds = RECT {
        left: p.x,
        top: p.y,
        right: p.x + size.width as i32,
        bottom: p.y + size.height as i32,
    };
    let logical_height = ((work.bottom - work.top) as f32 / scale)
        .floor()
        .clamp(400., ui.get_preferred_panel_height());
    if ui.get_panel_height() != logical_height {
        ui.set_panel_height(logical_height);
    }
    let position = panel_position(
        work,
        pet_bounds,
        (ui.get_panel_width() * scale).round() as i32,
        (logical_height * scale).round() as i32,
        (4. * scale).round() as i32,
    );
    ui.window().set_position(position);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_avoids_the_pet_and_respects_negative_origins() {
        let work = RECT {
            left: -1500,
            top: -100,
            right: 0,
            bottom: 750,
        };
        let position = |left, top| {
            panel_position(
                work,
                RECT {
                    left,
                    top,
                    right: left + 160,
                    bottom: top + 138,
                },
                400,
                440,
                4,
            )
        };
        assert_eq!(position(-160, 600), PhysicalPosition::new(-400, 156));
        assert_eq!(position(-1500, -100), PhysicalPosition::new(-1500, 42));
        assert_eq!(position(-160, 300), PhysicalPosition::new(-564, 149));
        assert_eq!(position(-1500, 300), PhysicalPosition::new(-1336, 149));
    }
    #[test]
    fn disconnected_monitors_and_oversized_windows_stay_reachable() {
        let work = RECT {
            left: 0,
            top: 30,
            right: 1280,
            bottom: 720,
        };
        assert_eq!(
            fit(work, PhysicalPosition::new(-900, 2000), 160, 138),
            PhysicalPosition::new(0, 582)
        );
        assert_eq!(
            fit(work, PhysicalPosition::new(2000, -500), 2000, 1000),
            PhysicalPosition::new(0, 30)
        );
    }
}
