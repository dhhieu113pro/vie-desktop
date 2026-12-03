use gpui_kit::{
    component::{ActiveTheme, StyledExt, h_flex, v_flex},
    *,
};

/// A CIT-style card with a persistent section heading and an independent body.
pub(super) fn panel(
    id: &'static str,
    title: &str,
    content: impl IntoElement,
    cx: &App,
) -> AnyElement {
    v_flex()
        .id(id)
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .child(
            div()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(cx.theme().border)
                .text_sm()
                .font_semibold()
                .child(title.to_owned()),
        )
        .child(v_flex().gap_3().p_4().min_w_0().child(content))
        .into_any_element()
}

/// Let narrower windows flow in reading order instead of shrinking controls.
pub(super) fn split(
    wide: bool,
    left_weight: f32,
    left: impl IntoElement,
    right: impl IntoElement,
) -> AnyElement {
    if wide {
        h_flex()
            .w_full()
            .items_start()
            .child(
                div()
                    .min_w_0()
                    .flex_shrink_0()
                    .w(relative(left_weight / 12.))
                    .pr_2()
                    .child(left),
            )
            .child(div().min_w_0().flex_1().pl_2().child(right))
            .into_any_element()
    } else {
        v_flex()
            .w_full()
            .gap_4()
            .child(left)
            .child(right)
            .into_any_element()
    }
}
