use super::*;

pub(super) fn routing(collect: &str, write: &str) -> StageModelRouting {
    if write.trim().is_empty() {
        StageModelRouting::single_model(collect.trim())
    } else {
        StageModelRouting::dual_stage(
            StageModelSpec::new(collect.trim()),
            StageModelSpec::new(write.trim()),
        )
    }
}

impl MosuApp {
    fn invalidate_endpoint(&mut self) {
        self.detect_request.cancel();
        self.detect_status = None;
        self.detected_models.clear();
        self.model_catalog = ModelCatalog::default();
        self.bot_request.cancel();
        self.invalidate_reply();
        self.invalidate_clone_profile();
        self.summary_request.cancel();
    }

    pub(super) fn update_settings(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WeChatPathChanged(p) => {
                self.wechat_data_path = p;
            }
            Message::QqNtPathChanged(p) => {
                self.qqnt_data_path = p;
            }
            Message::CollectModelChanged(m) => {
                self.collect_model_input = m;
            }
            Message::WriteModelChanged(m) => {
                self.write_model_input = m;
            }
            Message::BotModelChanged(m) => {
                self.bot_request.cancel();
                self.bot_model_input = m;
            }
            Message::ReplyModelChanged(m) => {
                self.invalidate_reply();
                self.reply_model_input = m;
            }
            Message::AnalyticsModelChanged(m) => {
                self.summary_request.cancel();
                self.analytics_model_input = m;
            }
            Message::CloneModelChanged(m) => {
                self.invalidate_clone_profile();
                self.clone_model_input = m;
            }
            Message::LlmBaseUrlChanged(url) => {
                if self.llm_base_url != url {
                    self.invalidate_endpoint();
                    self.llm_base_url = url;
                }
            }
            Message::LlmApiKeyChanged(key) => {
                if self.llm_api_key != key {
                    self.invalidate_endpoint();
                    self.llm_api_key = key;
                }
            }
            Message::LlmProtocolChanged(proto) => {
                if self.llm_protocol != proto {
                    self.invalidate_endpoint();
                    self.llm_protocol = proto;
                }
            }
            Message::DetectModels => {
                if self.detect_request.is_running() {
                    return Task::none();
                }
                if self.llm_base_url.trim().is_empty() {
                    self.detect_status = Some("请先填写模型接口地址。".into());
                    return Task::none();
                }

                self.detect_status = Some("正在从接口拉取可用模型列表...".to_string());
                let url = self.llm_base_url.clone();
                let key = self.llm_api_key.clone();
                let proto = self.llm_protocol;
                return self.detect_request.perform(
                    backend::detect_models_async(url, key, proto),
                    Message::ModelsDetected,
                );
            }
            Message::ModelsDetected(id, res) => {
                if !self.detect_request.finish(id) {
                    return Task::none();
                }
                match res {
                    Ok(models) => {
                        self.model_catalog = build_catalog_from_detected(
                            &models,
                            !self.llm_api_key.trim().is_empty(),
                        );
                        let count = self.model_catalog.total_models;
                        self.detected_models = models;
                        self.detect_status = Some(format!("已检测到 {count} 个模型"));
                        self.status_banner = Some(format!("已检测到 {count} 个模型"));
                    }
                    Err(err) => {
                        self.detect_status = Some(format!("模型检测失败: {err}"));
                        self.status_banner = Some(format!("模型检测失败: {err}"));
                    }
                }
            }
            Message::AssignCollectModel(m) => {
                self.collect_model_input = m;
                self.apply_stage_routing();
            }
            Message::AssignWriteModel(m) => {
                self.write_model_input = m;
                self.apply_stage_routing();
            }
            Message::AssignBotModel(m) => {
                self.bot_request.cancel();
                self.bot_model_input = m;
            }
            Message::SaveConfig => {
                self.save_current_config();
            }
            Message::ApplyStageRouting => {
                self.apply_stage_routing();
            }
            _ => unreachable!("invalid settings event"),
        }
        Task::none()
    }

    fn apply_stage_routing(&mut self) {
        self.stage_routing = routing(&self.collect_model_input, &self.write_model_input);
    }

    /// Saves current GUI settings into `config.json` while preserving unknown fields.
    pub fn save_current_config(&mut self) {
        let mut cfg = match GuiConfig::load_from(&self.config_path) {
            Ok(cfg) => cfg,
            Err(error) => {
                let message = format!("读取配置失败，已保留原文件。{error}");
                self.settings_save_status = Some(message.clone());
                self.status_banner = Some(message);
                return;
            }
        };
        cfg.db_path = non_empty_opt(&self.wechat_data_path);
        let wk = self.wechat_key_input.trim();
        if wk.len() == 64 && wk.chars().all(|c| c.is_ascii_hexdigit()) {
            cfg.key_hex = Some(wk.to_string());
            cfg.passphrase = None;
        } else {
            cfg.key_hex = None;
            cfg.passphrase = non_empty_opt(wk);
        }
        cfg.img_key_hex = non_empty_opt(&self.wechat_img_key_input);
        cfg.qqnt_db_path = non_empty_opt(&self.qqnt_data_path);
        cfg.qqnt_key = non_empty_opt(&self.qqnt_key_input);
        cfg.index_path = Some(self.db_path.display().to_string());
        cfg.onebot = Some(backend::GuiOneBotConfig {
            ws_url: self.onebot_ws_url.clone(),
            access_token: self.onebot_access_token.clone(),
            self_id: self.onebot_self_id.clone(),
        });

        let mut llm = cfg.llm.unwrap_or_default();
        llm.base_url = non_empty_opt(&self.llm_base_url);
        llm.api_key = non_empty_opt(&self.llm_api_key);
        // Do not resurrect a cleared credential through a legacy alias on restart.
        llm.extra.remove("baseUrl");
        llm.extra.remove("apiKey");
        llm.model = non_empty_opt(&self.collect_model_input);
        llm.write_model = non_empty_opt(&self.write_model_input);
        llm.bot_model = non_empty_opt(&self.bot_model_input);
        llm.reply_model = non_empty_opt(&self.reply_model_input);
        llm.analytics_model = non_empty_opt(&self.analytics_model_input);
        llm.clone_model = non_empty_opt(&self.clone_model_input);
        llm.protocol = self.llm_protocol;
        llm.detected_models = self.detected_models.clone();
        cfg.llm = Some(llm);

        match cfg.save_to(&self.config_path) {
            Ok(()) => {
                self.apply_stage_routing();
                self.settings_save_status = Some("配置已保存，当前角色路由已生效".to_string());
                self.status_banner = Some("配置已保存到 config.json".to_string());
            }
            Err(err) => {
                self.status_banner = Some(format!("配置保存失败: {err}"));
                self.settings_save_status = Some(err);
            }
        }
    }
}
