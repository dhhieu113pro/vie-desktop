use super::*;

impl Studio {
    pub(super) fn export_mp3_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("export-mp3")
            .outline()
            .label(if self.mp3_exporting {
                self.tr("Đang xuất MP3…", "Exporting MP3…")
            } else {
                self.tr("Xuất MP3", "Export MP3")
            })
            .disabled(
                self.mp3_exporting
                    || self.deleting
                    || self.selected.is_none()
                    || self.store.is_none(),
            )
            .on_click(cx.listener(|s, _, _, cx| s.export_mp3(cx)))
    }

    pub(super) fn export_mp3(&mut self, cx: &mut Context<Self>) {
        if self.mp3_exporting || self.deleting {
            return;
        }
        let (Some(store), Some(take)) = (&self.store, &self.selected) else {
            return;
        };
        let source = store.wav(take);
        let directory = dirs::download_dir().unwrap_or_else(|| store.root().to_owned());
        let picker = cx.prompt_for_new_path(&directory, Some("vie-take.mp3"));
        self.mp3_exporting = true;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = async {
                let Some(path) = picker.await?? else {
                    return Ok::<_, anyhow::Error>(false);
                };
                let path = if path.extension().is_none() {
                    path.with_extension("mp3")
                } else {
                    path
                };
                cx.background_executor()
                    .spawn(async move { audio_export::mp3(&source, &path, &AtomicBool::default()) })
                    .await?;
                Ok(true)
            }
            .await;
            let _ = this.update(cx, |s, cx| {
                s.mp3_exporting = false;
                match result {
                    Ok(true) => s.message = Some(s.tr("Đã xuất MP3.", "MP3 exported.").into()),
                    Ok(false) => {}
                    Err(error) => s.message = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
