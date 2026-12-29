//! Build the list from this machine's saved settings. An administrator may
//! choose a vision override, never a service URL, credential, path or program.
use super::{Command, Location, Row, State};
use crate::{HostConfig, config::secret_from, load_secrets};
use loki_helpers::Job;
use loki_providers::{
    OPENAI,
    residency::{Ollama, matches_name},
};
use std::{collections::HashMap, path::Path};
use toml::Table;

pub(super) enum Target {
    Helper(Job),
    Service {
        client: Ollama,
        name: String,
        endpoint: String,
        embedding: bool,
    },
}

#[derive(Default)]
pub(super) struct Plan {
    pub rows: Vec<Row>,
    pub tasks: Vec<(usize, Target)>,
}

fn text<'t>(table: &'t Table, field: &str) -> &'t str {
    table
        .get(field)
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .trim()
}

impl Plan {
    pub fn load(folder: &Path, location: Location<'_>, command: &Command) -> Result<Self, String> {
        let config = HostConfig::look(folder).map_err(|_| "無法讀取測試所需的模型設定")?;
        let secrets = load_secrets(folder).map_err(|_| "無法讀取本機服務設定")?;
        let mut plan = Self::default();
        match location {
            Location::Server => {
                if command.local_hearing || command.system_voice || command.wake {
                    return Err("伺服器不接受用戶端的語音偏好".into());
                }
                if command
                    .vision_model
                    .as_ref()
                    .is_some_and(|name| name.len() > 256 || name.contains(char::is_control))
                {
                    return Err("看圖模型名稱無效".into());
                }
                plan.host(&config, &secrets, command.vision_model.as_deref());
            }
            Location::Desktop {
                embedded,
                watch_enabled,
                local_vision,
                watch_model,
            } => {
                if command.vision_model.is_some() {
                    return Err("本機只使用已儲存的看圖設定".into());
                }
                if embedded {
                    plan.host(
                        &config,
                        &secrets,
                        (watch_enabled && !local_vision).then_some(watch_model),
                    );
                }
                if !command.system_voice {
                    plan.audio("朗讀", &config.voice, Job::Voice);
                }
                if command.local_hearing {
                    plan.built_in("本機聽寫", Job::Hearing);
                }
                if command.wake {
                    plan.built_in("語音喚醒", Job::Hearing);
                }
                if watch_enabled && local_vision {
                    plan.built_in("本機看圖", Job::Vision);
                }
            }
        }
        Ok(plan)
    }

    fn host(
        &mut self,
        config: &HostConfig,
        secrets: &HashMap<String, String>,
        vision: Option<&str>,
    ) {
        let mut add = |role, name: &str| {
            self.service(role, &config.model, name, secrets, false);
        };
        add("聊天", "");
        if config.commands.enabled {
            add("指令審查", &config.commands.reviewer);
        }
        if config.dream.enabled {
            add("記憶整理", &config.dream.model);
        }
        if let Some(name) = vision {
            add("看圖", name);
        }
        match text(&config.memory, "kind") {
            "" | "off" | "lexical" => (),
            "built_in" => self.built_in("記憶向量", Job::Memory),
            _ => self.service("記憶向量", &config.memory, "", secrets, true),
        }
        self.audio("聽寫", &config.hearing, Job::Hearing);
    }

    fn audio(&mut self, role: &str, table: &Table, job: Job) {
        match text(table, "kind") {
            "" | "off" => (),
            "built_in" => self.built_in(role, job),
            kind => {
                let model = text(table, "model");
                self.skip(
                    role,
                    if model.is_empty() { kind } else { model },
                    "外部語音服務，未傳送文字或錄音",
                );
            }
        }
    }

    fn row(&mut self, role: &str, name: &str) -> usize {
        self.rows.push(Row {
            role: role.to_owned(),
            name: name.into(),
            state: State::Queued,
            detail: String::new(),
            vram_mb: None,
            source: None,
        });
        self.rows.len() - 1
    }

    fn skip(&mut self, role: &str, name: &str, detail: &str) {
        let index = self.row(role, name);
        self.rows[index].status(State::Skipped, detail);
    }

    fn join(&mut self, index: usize, role: &str) {
        self.rows[index].role.push('、');
        self.rows[index].role.push_str(role);
    }

    fn built_in(&mut self, role: &str, job: Job) {
        if let Some(&(i, _)) = self
            .tasks
            .iter()
            .find(|(_, it)| matches!(it,Target::Helper(found) if *found==job))
        {
            self.join(i, role);
            return;
        }
        let name = match job {
            Job::Voice => "VoxCPM2 Q8_0",
            Job::Vision => "Qwen3-VL 4B Q4_K_M",
            Job::Memory => "Snowflake Arctic Embed L v2.0",
            Job::Hearing => "Cohere Transcribe 2 Nano",
        };
        let index = self.row(role, name);
        self.tasks.push((index, Target::Helper(job)));
    }

    fn service(
        &mut self,
        role: &str,
        table: &Table,
        name: &str,
        secrets: &HashMap<String, String>,
        embedding: bool,
    ) {
        let name = if name.trim().is_empty() {
            text(table, "model")
        } else {
            name.trim()
        };
        let kind = text(table, "kind");
        if kind == "scripted" {
            return;
        }
        let raw = text(table, "base_url").trim_end_matches('/');
        if kind != OPENAI || name.is_empty() {
            self.skip(
                role,
                if name.is_empty() { kind } else { name },
                "此服務不提供本機模型常駐控制",
            );
            return;
        }
        if let Some(&(i, _)) = self.tasks.iter().find(|(_, it)| {
            matches!(it,
            Target::Service{endpoint,name:found,..} if endpoint==raw && matches_name(name,found))
        }) {
            self.join(i, role);
            return;
        }
        let key_name = text(table, "api_key_env");
        let key = (!key_name.is_empty())
            .then(|| secret_from(secrets, key_name))
            .flatten();
        let Ok(client) = Ollama::new(raw, key) else {
            self.skip(role, name, "僅支援這台電腦上的 Ollama，未呼叫外部服務");
            return;
        };
        let index = self.row(role, name);
        self.tasks.push((
            index,
            Target::Service {
                client,
                name: name.to_owned(),
                endpoint: raw.to_owned(),
                embedding,
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn command() -> Command {
        serde_json::from_value(
            json!({"op":"start","id":"0123456789abcdef","wake":true,"local_hearing":true}),
        )
        .unwrap()
    }

    #[test]
    fn a_shared_model_is_only_counted_once_and_only_enabled_roles_are_included() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = HostConfig::look(dir.path()).unwrap();
        cfg.model = toml::from_str(
            "kind='openai_compatible'\nbase_url='http://127.0.0.1:11434/v1'\nmodel='loki'",
        )
        .unwrap();
        cfg.commands.enabled = true;
        cfg.commands.reviewer = "loki:latest".into();
        cfg.dream.model = "disabled".into();
        let mut plan = Plan::default();
        plan.host(&cfg, &HashMap::new(), Some(""));
        assert_eq!(plan.tasks.len(), 1);
        assert_eq!(plan.rows[0].role, "聊天、指令審查、看圖");
        cfg.dream.enabled = true;
        cfg.commands.enabled = false;
        let mut plan = Plan::default();
        plan.host(&cfg, &HashMap::new(), Some("screens"));
        assert_eq!(plan.tasks.len(), 3);
        assert_eq!(plan.rows[0].role, "聊天");
    }

    #[test]
    fn remote_mode_only_loads_local_client_jobs_and_merges_wake_and_dictation() {
        let dir = tempfile::tempdir().unwrap();
        for section in ["voice", "hearing", "memory"] {
            HostConfig::replace_table(
                dir.path(),
                section,
                &toml::from_str("kind='built_in'").unwrap(),
            )
            .unwrap();
        }
        let mut cmd = command();
        let view = Location::Desktop {
            embedded: false,
            watch_enabled: true,
            local_vision: true,
            watch_model: "",
        };
        let plan = Plan::load(dir.path(), view, &cmd).unwrap();
        assert_eq!(plan.rows.len(), 3);
        assert_eq!(plan.rows[1].role, "本機聽寫、語音喚醒");
        cmd.system_voice = true;
        let plan = Plan::load(dir.path(), view, &cmd).unwrap();
        assert_eq!(plan.rows.len(), 2);
        assert!(Plan::load(dir.path(), Location::Server, &cmd).is_err());
    }

    #[test]
    fn external_models_never_get_a_job_and_secrets_stay_out_of_reports() {
        let mut plan = Plan::default();
        let service:Table=toml::from_str("kind='openai_compatible'\nbase_url='https://external.invalid/v1'\nmodel='user-model'\napi_key_env='API_TEST_KEY'").unwrap();
        plan.service(
            "聊天",
            &service,
            "",
            &HashMap::from([("API_TEST_KEY".into(), "private_token".into())]),
            false,
        );
        assert!(plan.tasks.is_empty());
        assert_eq!(plan.rows[0].state, State::Skipped);
        let output = serde_json::to_string(&plan.rows).unwrap();
        assert!(!output.contains("private_token") && !output.contains("external.invalid"));
    }
}
