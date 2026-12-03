use super::*;

impl Studio {
    pub(super) fn about(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        v_flex()
            .gap_4()
            .child(div().text_2xl().font_semibold().child("Vie Studio"))
            .child(div().text_sm().child(self.tr("Phòng thu giọng đọc ngoại tuyến", "Offline Voice Studio")))
            .child(div().text_sm().child(format!("{} {}", self.tr("Phiên bản", "Version"), env!("CARGO_PKG_VERSION"))))
            .child(div().text_sm().child(self.tr(
                "Vie tạo giọng trực tiếp trên máy sau khi bạn cài bộ máy và giọng đọc. Kịch bản và bản thu không cần tải lên để tổng hợp.",
                "Vie generates speech on this computer after you install an engine and its voices. Synthesis does not require uploading scripts or recordings.",
            )))
            .child(Button::new("about-engines").outline()
                .label(self.tr("Bộ máy & giọng đọc", "Engines and voices"))
                .on_click(cx.listener(|s, _, _, cx| { s.page = Page::Setup; cx.notify(); })))
    }

    pub(super) fn clone_info(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        workspace::panel(
            "custom-voices-panel",
            self.tr("Giọng tùy chỉnh", "Custom voices"),
            v_flex().gap_3()
                .child(div().text_sm().text_color(muted).child(self.tr(
                    "Tạo giọng từ bản thu chưa có trong Vie Desktop. Bạn vẫn có thể dùng giọng có sẵn từ bộ máy đã cài.",
                    "Vie Desktop cannot create a voice from a recording yet. You can still use presets from an installed engine.",
                )))
                .child(Button::new("custom-voices-presets")
                    .outline().label(self.tr("Xem giọng có sẵn", "Browse preset voices"))
                    .on_click(cx.listener(|s, _, _, cx| { s.page = Page::Studio; cx.notify(); }))),
            cx,
        )
    }
}
