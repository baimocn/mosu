use super::*;

impl MosuApp {
    pub(super) fn update_moments(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::MomentFilterChanged(value) => {
                self.moment_filter = value;
                self.moment_limit = 20;
                return self.queue_moment_media_tasks();
            }
            Message::ToggleMomentMediaOnly => {
                self.moment_media_only = !self.moment_media_only;
                self.moment_limit = 20;
                return self.queue_moment_media_tasks();
            }
            Message::MoreMoments => {
                self.moment_limit += 20;
                return self.queue_moment_media_tasks();
            }
            Message::MomentsLoaded(id, result) => {
                if !self.moments_request.finish(id) {
                    return Task::none();
                }
                match result {
                    Ok(page) => {
                        self.moment_offset = page.offset;
                        self.moment_has_more = page.has_more;
                        self.moment_images.clear();
                        self.moment_external_request.cancel();
                        self.moment_external_status = None;
                        self.moments = page.items;
                        self.moment_limit = 20;
                        return Task::batch([
                            self.queue_moment_media_tasks(),
                            iced::widget::operation::snap_to(
                                iced::widget::Id::new("mosu-timeline"),
                                iced::widget::scrollable::RelativeOffset::START,
                            ),
                        ]);
                    }
                    Err(error) => self.status_banner = Some(error),
                }
            }
            Message::RefreshMoments | Message::MomentPageChanged(_) => {
                let offset = if let Message::MomentPageChanged(value) = message {
                    value
                } else {
                    0
                };
                if self.using_demo_fallback {
                    return Task::none();
                }

                let path = self.db_path.clone();
                return self.moments_request.perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            backend::read_moments_page(&path, offset)
                        })
                        .await
                        .map_err(|e| format!("朋友圈读取任务异常：{e}"))?
                    },
                    Message::MomentsLoaded,
                );
            }
            Message::OpenMomentMedia { key, kind, caption } => {
                self.media_preview = Some(MediaPreview { key, kind, caption });
                return self.open_window(WindowKind::Media);
            }
            Message::OpenMomentMediaExternal {
                source,
                moment_id,
                media_index,
            } => {
                let Some(moment) = self
                    .moments
                    .iter()
                    .find(|moment| moment.source == source && moment.id == moment_id)
                    .cloned()
                else {
                    return Task::none();
                };
                let Some(media) = moment.media.get(media_index).cloned() else {
                    return Task::none();
                };
                self.moment_external_status = Some("正在准备媒体并交给系统播放器…".to_string());

                return self.moment_external_request.perform(
                    backend::open_media_external_async(
                        moment.source,
                        media,
                        format!("moment_{moment_id}_{media_index}"),
                    ),
                    Message::MomentMediaExternalOpened,
                );
            }
            Message::MomentMediaExternalOpened(request, result) => {
                if !self.moment_external_request.finish(request) {
                    return Task::none();
                }
                self.moment_external_status = Some(match result {
                    Ok(path) => format!("已交给系统打开: {path}"),
                    Err(error) => format!("系统打开失败: {error}"),
                });
            }
            _ => unreachable!("invalid moments event"),
        }
        Task::none()
    }

    pub fn visible_moments(&self) -> impl Iterator<Item = &Moment> {
        let needle = self.moment_filter.trim().to_lowercase();
        self.moments.iter().filter(move |moment| {
            (!self.moment_media_only || !moment.media.is_empty())
                && (needle.is_empty()
                    || moment.content.to_lowercase().contains(&needle)
                    || moment.author_name.to_lowercase().contains(&needle))
        })
    }

    pub(super) fn queue_moment_media_tasks(&mut self) -> Task<Message> {
        if (self.active_tab != NavTab::Moments
            && !self
                .windows
                .values()
                .any(|kind| *kind == WindowKind::Moments))
            || self.demo_mode
            || self.using_demo_fallback
        {
            return Task::none();
        }
        let images: Vec<_> = self
            .visible_moments()
            .take(self.moment_limit)
            .flat_map(|moment| {
                moment
                    .media
                    .iter()
                    .take(4)
                    .enumerate()
                    .map(move |(index, media)| (MediaKey::moment(moment, index), media.clone()))
            })
            .collect();
        self.moment_images.load(images)
    }
}
