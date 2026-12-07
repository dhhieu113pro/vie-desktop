use std::{cell::Cell, rc::Rc};

use super::*;

pub(super) fn register(window: &Window, cx: &mut Context<Studio>) {
    let studio = cx.entity().downgrade();
    let open = Rc::new(Cell::new(false));
    window.on_window_should_close(cx, move |window, cx| {
        let Some(studio) = studio.upgrade() else {
            return true;
        };
        show(window, cx, &studio, &open);
        false
    });
}

#[cfg(all(test, feature = "ui-smoke"))]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    #[ignore = "run with an isolated VIE_DESKTOP_DATA_DIR"]
    fn close_confirmation_keeps_window_open_until_confirmed() {
        let mut app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            Some("Close confirmation test"),
            gpui_kit::platform::current_platform(true).text_system(),
        );
        let (handle, studio) = app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Default::default(),
                        size: size(px(1040.), px(780.)),
                    })),
                    focus: false,
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| Studio::new(window, cx)),
            )
            .unwrap()
        });
        let open = Rc::new(Cell::new(false));
        app.update_window(handle, |_, window, cx| {
            show(window, cx, &studio, &open);
            show(window, cx, &studio, &open);
            window.render_frame(cx);
            assert_eq!(window.find_all("ok").len(), 1);
            window.click("cancel", cx);
            assert!(!open.get());
            assert!(!window.has_active_dialog(cx));

            show(window, cx, &studio, &open);
            window.render_frame(cx);
            window.press("escape", cx);
            assert!(!open.get());
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();
        app.update_window(handle, |_, window, cx| {
            show(window, cx, &studio, &open);
            window.render_frame(cx);
            window.click("ok", cx);
        })
        .unwrap();
        app.run_until_parked();
        assert!(app.update_window(handle, |_, _, _| ()).is_err());
    }
}

fn show(window: &mut Window, cx: &mut App, studio: &Entity<Studio>, open: &Rc<Cell<bool>>) {
    if open.replace(true) {
        return;
    }
    let studio = studio.read(cx);
    let title = studio.tr("Đóng Vie Voices?", "Close Vie Voices?");
    let close = studio.tr("Đóng ứng dụng", "Close app");
    let cancel = studio.tr("Hủy", "Cancel");
    let warning = studio.has_active_jobs().then(|| {
        studio.tr(
            "Đóng ứng dụng sẽ dừng các công việc đang chạy.",
            "Closing the app will interrupt running jobs.",
        )
    });
    let open = open.clone();
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let open = open.clone();
        dialog
            .centered()
            .confirm()
            .title(title)
            .when_some(warning, |dialog, warning| dialog.description(warning))
            .cancel_text(cancel)
            .ok_text(close)
            .on_close(move |_, _, _| open.set(false))
            .on_ok(|_, window, _| {
                window.remove_window();
                true
            })
    });
}
