use super::*;
use gpui_kit::{
    assets::IconName,
    component::{Selectable, Sizable},
};

fn clean(text: &str) -> String {
    text.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn stats(text: &str, english: bool, speed: u32) -> String {
    let chars = text.chars().count();
    let speech = text
        .replace("[nghỉ 1s]", " ")
        .replace("[cười]", " ")
        .replace("[thở dài]", " ")
        .replace("[hắng giọng]", " ");
    let words = speech.split_whitespace().count();
    let sentences = speech
        .split(['.', '?', '!', '…', '\n'])
        .filter(|s| !s.trim().is_empty())
        .count();
    let secs = (words as f64 * 40. / speed.max(1) as f64).ceil() as usize
        + text.matches("[nghỉ 1s]").count();
    if english {
        format!("{chars} chars · {words} words · {sentences} sentences · ~{secs}s")
    } else {
        format!("{chars} ký tự · {words} từ · {sentences} câu · ~{secs} giây")
    }
}

const SAMPLES: [(&str, &str, &str, &str); 5] = [
    (
        "Giới thiệu",
        "Intro",
        "Xin chào, mình là trợ lý đọc của Vie. Hãy chọn một giọng bạn thích và cùng nghe thử nhé!",
        "Welcome to Vie. Choose a voice and listen to your first recording.",
    ),
    (
        "Cảm xúc",
        "Expressive",
        "[cười] Thật à? Mình cứ nghĩ bạn quên rồi. [thở dài] May mà vẫn còn kịp!",
        "[cười] Really? I thought you forgot. [thở dài] We still have time!",
    ),
    (
        "Thuyết minh",
        "Narration",
        "Khi mặt trời vừa ló dạng, những chiếc thuyền đầu tiên đã rời bến. Trên mặt nước, từng vệt sáng trải dài về phía chân trời.",
        "At sunrise, the first boats left the harbor. Ribbons of light stretched across the water.",
    ),
    (
        "Kể chuyện",
        "Story",
        "Chiều hôm ấy, An tìm thấy một chiếc chìa khóa nhỏ trong ngăn bàn của ông. Trên thân chìa có khắc tên mình.",
        "That afternoon, An found a tiny key in an old desk. Her name was engraved on it.",
    ),
    (
        "Quảng cáo",
        "Ad",
        "Một ngày mới bắt đầu bằng hương cà phê rang mộc. Ghé quán sáng nay để chọn hương vị dành riêng cho bạn.",
        "Start the day with freshly roasted coffee. Stop by this morning to find your favorite blend.",
    ),
];

impl Studio {
    pub(super) fn expressions(
        &self,
        clone: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let engine = if clone { Engine::Turbo } else { self.engine };
        let field = if clone {
            &self.clone_ui.text
        } else {
            &self.text
        };
        h_flex()
            .gap_1()
            .flex_wrap()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.tr("Cảm xúc", "Expression")),
            )
            .children(
                [
                    ("Cười", "Laugh", "[cười]", IconName::Sparkles),
                    (
                        "Hắng giọng",
                        "Clear throat",
                        "[hắng giọng]",
                        IconName::Megaphone,
                    ),
                    ("Thở dài", "Sigh", "[thở dài]", IconName::Wind),
                    ("Nghỉ 1s", "Pause 1s", "[nghỉ 1s]", IconName::Pause),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (vi, en, tag, icon))| {
                    let field = field.clone();
                    let allowed = engine == Engine::Turbo
                        || (engine == Engine::Supertonic && (i == 0 || i == 2));
                    Button::new(("expression", i))
                        .small()
                        .px_2()
                        .text_xs()
                        .outline()
                        .icon(icon)
                        .label(self.tr(vi, en))
                        .disabled(
                            !allowed
                                || self.busy
                                || (clone
                                    && (self.clone_ui.recording.is_some() || self.clone_choosing)),
                        )
                        .tooltip(if allowed {
                            tag
                        } else {
                            self.tr("Dùng VieNeu Turbo để bật", "Available with VieNeu Turbo")
                        })
                        .on_click(cx.listener(move |_, _, w, cx| {
                            field.update(cx, |t, cx| {
                                t.insert(format!(" {tag} "), w, cx);
                                t.focus(w, cx);
                            });
                            cx.notify();
                        }))
                }),
            )
    }

    pub(super) fn script_editor(
        &self,
        wide: bool,
        height: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let value = self.text.read(cx).value();
        let muted = cx.theme().muted_foreground;
        let size = if wide {
            (height - px(432.)).max(px(155.))
        } else {
            px(210.)
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .child(self.tr("Đọc văn bản", "Text to speech")),
                    )
                    .child(div().text_xs().text_color(muted).child(stats(
                        &value,
                        self.english,
                        self.speed as u32,
                    ))),
            )
            .child(
                v_flex()
                    .rounded_lg()
                    .border_1()
                    .border_color(cx.theme().border)
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .bg(cx.theme().muted)
                            .p_2()
                            .gap_1()
                            .child(
                                h_flex().gap_1().flex_wrap().children(
                                    [
                                        ("clean-text", "Làm sạch", "Clean", IconName::Eraser),
                                        (
                                            "script-dictionary",
                                            "Từ điển",
                                            "Dictionary",
                                            IconName::BookOpen,
                                        ),
                                        ("paste-text", "Dán", "Paste", IconName::Clipboard),
                                        ("copy-text", "Chép", "Copy", IconName::Copy),
                                        ("clear-text", "Xóa", "Clear", IconName::Trash),
                                        ("import-text", "TXT", "TXT", IconName::FileText),
                                    ]
                                    .into_iter()
                                    .map(
                                        |(id, vi, en, icon)| {
                                            Button::new(id)
                                                .small()
                                                .px_2()
                                                .text_xs()
                                                .ghost()
                                                .icon(icon)
                                                .when(id != "import-text", |b| {
                                                    b.label(self.tr(vi, en))
                                                })
                                                .tooltip(self.tr(vi, en))
                                                .accessibility_label(self.tr(vi, en))
                                                .disabled(
                                                    self.busy
                                                        || (value.is_empty()
                                                            && matches!(
                                                                id,
                                                                "clean-text"
                                                                    | "copy-text"
                                                                    | "clear-text"
                                                            )),
                                                )
                                                .on_click(cx.listener(move |s, _, w, cx| {
                                                    let current =
                                                        s.text.read(cx).value().to_string();
                                                    match id {
                                                        "script-dictionary" => {
                                                            s.audition.stop();
                                                            s.page = Page::Dictionary;
                                                        }
                                                        "import-text" => {
                                                            s.import_text(false, w, cx)
                                                        }
                                                        "copy-text" => cx.write_to_clipboard(
                                                            ClipboardItem::new_string(current),
                                                        ),
                                                        "paste-text" => {
                                                            if let Some(text) = cx
                                                                .read_from_clipboard()
                                                                .and_then(|c| c.text())
                                                            {
                                                                s.text.update(cx, |t, cx| {
                                                                    t.replace(text, w, cx);
                                                                    t.focus(w, cx);
                                                                });
                                                            }
                                                        }
                                                        _ => s.text.update(cx, |t, cx| {
                                                            t.set_value(
                                                                if id == "clean-text" {
                                                                    clean(&current)
                                                                } else {
                                                                    String::new()
                                                                },
                                                                w,
                                                                cx,
                                                            )
                                                        }),
                                                    }
                                                    cx.notify();
                                                }))
                                        },
                                    ),
                                ),
                            )
                            .child(self.expressions(false, cx)),
                    )
                    .child(
                        div()
                            .p_2()
                            .child(Textarea::new(&self.text).h(size).disabled(self.busy)),
                    )
                    .child(
                        h_flex()
                            .px_2()
                            .py_2()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .gap_1()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(self.tr("Mẫu", "Samples")),
                            )
                            .children(SAMPLES.into_iter().enumerate().map(
                                |(i, (vi, en, a, b))| {
                                    let sample = self.tr(a, b);
                                    let enabled = i != 1 || self.engine != Engine::Kokoro;
                                    Button::new(("script-template", i))
                                        .xsmall()
                                        .px_1()
                                        .text_xs()
                                        .rounded_full()
                                        .ghost()
                                        .label(self.tr(vi, en))
                                        .selected(value.as_ref() == sample)
                                        .disabled(self.busy || !enabled)
                                        .on_click(cx.listener(move |s, _, w, cx| {
                                            s.text.update(cx, |t, cx| {
                                                if t.value().trim().is_empty() {
                                                    t.insert(sample, w, cx)
                                                } else {
                                                    t.insert(format!("\n{sample}"), w, cx)
                                                }
                                                t.focus(w, cx);
                                            });
                                            cx.notify();
                                        }))
                                },
                            )),
                    ),
            )
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn cleans_and_counts() {
        assert_eq!(
            super::clean("  Xin  chào!\n\n  Bạn  ơi. "),
            "Xin chào!\nBạn ơi."
        );
        assert!(
            super::stats("Xin chào! [nghỉ 1s] Bạn ơi?", false, 100)
                .ends_with("4 từ · 2 câu · ~3 giây")
        );
    }
}
