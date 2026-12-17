use std::{io, sync::mpsc, thread};
use windows_sys::Win32::{
    System::Threading::GetCurrentThreadId,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Shortcut {
    Capture = 1,
    Record = 2,
}

pub struct Hotkey {
    thread_id: u32,
    worker: Option<thread::JoinHandle<()>>,
}

impl Hotkey {
    pub fn register(
        callback: impl Fn(Shortcut) + Send + 'static,
    ) -> io::Result<(Self, Vec<Shortcut>)> {
        Self::register_keys([VK_V, VK_N], callback)
    }

    fn register_keys(
        [capture, record]: [VIRTUAL_KEY; 2],
        callback: impl Fn(Shortcut) + Send + 'static,
    ) -> io::Result<(Self, Vec<Shortcut>)> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || unsafe {
            // Blocking message loop: no polling timer or clipboard monitoring.
            let mut message: MSG = std::mem::zeroed();
            PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            let mut failed = Vec::new();
            let mut registered = Vec::new();
            for (shortcut, key) in [(Shortcut::Capture, capture), (Shortcut::Record, record)] {
                if RegisterHotKey(
                    std::ptr::null_mut(),
                    shortcut as i32,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    key as u32,
                ) == 0
                {
                    failed.push(shortcut);
                } else {
                    registered.push(shortcut);
                }
            }
            if registered.is_empty() {
                let _ = sender.send(Err(io::Error::last_os_error()));
                return;
            }
            let _ = sender.send(Ok((GetCurrentThreadId(), failed)));
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                if message.message == WM_HOTKEY {
                    if let Some(&action) = registered
                        .iter()
                        .find(|&&action| action as usize == message.wParam)
                    {
                        callback(action);
                    }
                }
            }
            for shortcut in registered {
                UnregisterHotKey(std::ptr::null_mut(), shortcut as i32);
            }
        });
        match receiver.recv().map_err(io::Error::other)? {
            Ok((thread_id, failed)) => Ok((
                Self {
                    thread_id,
                    worker: Some(worker),
                },
                failed,
            )),
            Err(error) => {
                let _ = worker.join();
                Err(error)
            }
        }
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        unsafe {
            PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn message_delivery_and_unregister() {
        // Exercise the same native registration and conflict paths without
        // taking shortcuts from the user's running copy of the app.
        let keys = [VK_F23, VK_F24];
        let (sender, receiver) = mpsc::channel();
        let (hotkey, failed) = Hotkey::register_keys(keys, move |key| {
            let _ = sender.send(key);
        })
        .expect("Ctrl+Alt+F23 and Ctrl+Alt+F24 are needed for this check");
        assert!(failed.is_empty(), "unavailable shortcuts: {failed:?}");
        for key in [Shortcut::Record, Shortcut::Capture] {
            unsafe {
                assert_ne!(
                    PostThreadMessageW(hotkey.thread_id, WM_HOTKEY, key as usize, 0),
                    0
                );
            }
            assert_eq!(
                receiver
                    .recv_timeout(std::time::Duration::from_secs(2))
                    .unwrap(),
                key
            );
        }
        assert!(Hotkey::register_keys(keys, |_| {}).is_err());
        drop(hotkey);
        let (again, failed) = Hotkey::register_keys(keys, |_| {}).unwrap();
        assert!(failed.is_empty());
        drop(again);

        // A conflict on Record must not break Capture.
        unsafe {
            assert_ne!(
                RegisterHotKey(
                    std::ptr::null_mut(),
                    41,
                    MOD_CONTROL | MOD_ALT,
                    keys[1] as u32
                ),
                0
            );
        }
        let result = Hotkey::register_keys(keys, |_| {});
        unsafe {
            UnregisterHotKey(std::ptr::null_mut(), 41);
        }
        let (_remaining, failed) = result.unwrap();
        assert_eq!(failed, [Shortcut::Record]);
    }
}
