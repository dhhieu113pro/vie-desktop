use super::*;

impl Studio {
    pub(super) fn video_export_controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let current = self.selected.as_ref().filter(|t| t.has_subtitles);
        let hint = if let Some(take) = current {
            format!(
                "{}: “{}” · {:.1} s",
                self.tr("Bản đang chọn", "Selected take"),
                take.excerpt,
                take.duration
            )
        } else {
            self.tr(
                "Tạo hoặc chọn một bản lồng tiếng trong Lịch sử.",
                "Generate audio or select a subtitle take in History.",
            )
            .into()
        };
        v_flex().gap_2().pt_4().border_t_1().border_color(cx.theme().border)
            .child(div().font_semibold().child(self.tr("Lồng tiếng video", "Video dubbing")))
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Chọn MP4/MOV để thay âm gốc bằng bản đang chọn và thêm phụ đề có thể bật/tắt. Giữ khung hình cuối nếu lời thoại dài hơn. Cần FFmpeg và ffprobe.",
                "Choose an MP4/MOV to replace its audio with the selected take and add selectable captions. If speech runs longer, the last frame holds. Requires FFmpeg and ffprobe.",
            )))
            .child(div().text_sm().text_color(muted).child(hint))
            .child(h_flex().gap_2().flex_wrap()
                .child(Button::new("video-export").outline()
                    .label(if self.video_export.is_some() { self.tr("Đang xuất video…", "Exporting video…") } else {
                        self.tr("Chọn video và xuất MP4…", "Choose video and export MP4…")
                    })
                    .disabled(self.busy || self.deleting || current.is_none() || self.store.is_none())
                    .on_click(cx.listener(|s, _, _, cx| s.export_dubbed_video(cx))))
                .child(Button::new("video-stop").ghost().label(self.tr("Dừng xuất", "Cancel video export"))
                    .disabled(self.video_export.as_ref().is_none_or(|c| c.load(Ordering::Relaxed)))
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(cancel) = &s.video_export { cancel.store(true, Ordering::Relaxed); }
                        cx.notify();
                    }))))
    }

    fn export_dubbed_video(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.deleting {
            return;
        }
        let Some(take) = self.selected.as_ref().filter(|t| t.has_subtitles) else {
            return;
        };
        let Some(store) = &self.store else {
            return;
        };
        let wav = store.wav(take);
        let captions = store.subtitle_file(take);
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                self.tr("Chọn video MP4 hoặc MOV", "Choose an MP4 or MOV video")
                    .into(),
            ),
        });
        let cancel = Arc::new(AtomicBool::new(false));
        self.video_export = Some(cancel.clone());
        self.busy = true;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = async {
                let Some(video) = picker.await??.and_then(|paths| paths.into_iter().next()) else {
                    return Ok::<_, anyhow::Error>(None);
                };
                media::check(&cancel)?;
                let suggested = video
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("{s}-dubbed.mp4"))
                    .unwrap_or_else(|| String::from("vie-dubbed.mp4"));
                let parent = video
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(PathBuf::from)
                    .or_else(dirs::video_dir)
                    .unwrap_or_else(std::env::temp_dir);
                let dest_picker = this.update(cx, |_, cx| {
                    cx.prompt_for_new_path(&parent, Some(&suggested))
                })?;
                let Some(destination) = dest_picker.await?? else {
                    return Ok(None);
                };
                let destination = if destination.extension().is_none() {
                    destination.with_extension("mp4")
                } else {
                    destination
                };
                let path = destination.clone();
                cx.background_executor()
                    .spawn(async move { dubbing::export(&video, &wav, &captions, &path, &cancel) })
                    .await?;
                Ok(Some(destination))
            }
            .await;
            let _ = this.update(cx, |s, cx| {
                s.video_export = None;
                s.busy = false;
                s.message = match result {
                    Ok(Some(path)) => Some(format!(
                        "{}: {}",
                        s.tr("Đã xuất video lồng tiếng", "Dubbed video exported"),
                        path.display()
                    )),
                    Ok(None) => None,
                    Err(error) => Some(format!("{error:#}")),
                };
                cx.notify();
            });
        })
        .detach();
    }
}
