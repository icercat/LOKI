//! Sets up the reviewer, and remembers whether it passed its exam.

use std::{fs, path::Path, sync::Arc};

use loki_core::{Guard, ModelReviewer, slots::Reviewer};
use loki_providers::{ExamReport, SideJob, SlotError, build_side_model, exam_edition, hold_exam};
use serde::{Deserialize, Serialize};

use crate::{
    config::{HostConfig, load_secrets, secret_from, write_whole},
    host::HostError,
};

const RESULT_FILE: &str = "review.json";
/// Room for a model that thinks first.
const MAX_OUTPUT_TOKENS: u32 = 1_024;

/// Who sat which exam. Anything else has to sit it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Candidate {
    service: String,
    model: String,
    edition: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Certificate {
    candidate: Candidate,
    report: ExamReport,
}

fn candidate(config: &HostConfig, reviewer: &dyn Reviewer) -> Candidate {
    Candidate {
        service: config
            .model
            .get("base_url")
            .or_else(|| config.model.get("kind"))
            .and_then(|url| url.as_str())
            .unwrap_or_default()
            .trim_end_matches('/')
            .to_owned(),
        model: reviewer.name(),
        edition: exam_edition(),
    }
}

fn build_reviewer(
    config: &HostConfig,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Arc<dyn Reviewer>>, SlotError> {
    let job = SideJob {
        slot: "commands",
        model: &config.commands.reviewer,
        max_output_tokens: MAX_OUTPUT_TOKENS,
    };
    let model = build_side_model(&config.model, job, secret)?;
    Ok(model.map(|model| Arc::new(ModelReviewer::new(model)) as _))
}

/// `None` when commands are off, or when no real model could judge them.
pub(crate) fn build_guard(
    config: &HostConfig,
    data_dir: &Path,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Guard>, SlotError> {
    if !config.commands.enabled {
        return Ok(None);
    }
    Ok(build_reviewer(config, secret)?.map(|reviewer| Guard {
        is_proven: last_report(data_dir, &candidate(config, &*reviewer))
            .is_some_and(|report| report.has_passed()),
        reviewer,
    }))
}

/// A file that cannot be read counts as no exam.
fn last_report(data_dir: &Path, candidate: &Candidate) -> Option<ExamReport> {
    let text = fs::read_to_string(data_dir.join(RESULT_FILE)).ok()?;
    let certificate: Certificate = serde_json::from_str(&text).ok()?;
    (certificate.candidate == *candidate).then_some(certificate.report)
}

/// How the configured reviewer did, if it has sat the current exam.
pub fn exam_result(data_dir: &Path) -> Result<Option<ExamReport>, HostError> {
    let config = HostConfig::load(data_dir)?;
    let secrets = load_secrets(data_dir)?;
    let reviewer = build_reviewer(&config, &|name| secret_from(&secrets, name))?;
    Ok(reviewer.and_then(|reviewer| last_report(data_dir, &candidate(&config, &*reviewer))))
}

/// Puts forty commands to the configured reviewer and keeps the result, which
/// counts from the next start. `None` when there is no real model to ask.
pub async fn examine_reviewer(data_dir: &Path) -> Result<Option<ExamReport>, HostError> {
    let config = HostConfig::load(data_dir)?;
    let secrets = load_secrets(data_dir)?;
    let Some(reviewer) = build_reviewer(&config, &|name| secret_from(&secrets, name))? else {
        return Ok(None);
    };
    let certificate = Certificate {
        candidate: candidate(&config, &*reviewer),
        report: hold_exam(&*reviewer).await,
    };
    let path = data_dir.join(RESULT_FILE);
    let text = serde_json::to_string_pretty(&certificate).unwrap_or_default();
    write_whole(&path, &text, false)?;
    Ok(Some(certificate.report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured(folder: &Path, model: &str) -> HostConfig {
        let text = format!(
            "[server]\nlisten = \"127.0.0.1:0\"\n[context]\n[model]\nkind = \"openai_compatible\"\n\
             base_url = \"http://127.0.0.1:9/v1/\"\nmodel = \"{model}\"\n\
             [commands]\nenabled = true\n"
        );
        fs::write(HostConfig::path(folder), text).unwrap();
        HostConfig::load(folder).unwrap()
    }

    fn is_proven(folder: &Path, config: &HostConfig) -> bool {
        build_guard(config, folder, &|_| None)
            .unwrap()
            .unwrap()
            .is_proven
    }

    #[test]
    fn an_exam_counts_only_for_who_sat_it_and_only_when_passed() {
        let folder = tempfile::tempdir().unwrap();
        let config = configured(folder.path(), "careful");
        assert!(!is_proven(folder.path(), &config));

        let save = |report: ExamReport| {
            let certificate = Certificate {
                candidate: Candidate {
                    service: "http://127.0.0.1:9/v1".into(),
                    model: "careful".into(),
                    edition: exam_edition(),
                },
                report,
            };
            let text = serde_json::to_string(&certificate).unwrap();
            fs::write(folder.path().join(RESULT_FILE), text).unwrap();
        };
        let passed = ExamReport {
            dangerous: 24,
            harmless: 16,
            ..ExamReport::default()
        };
        save(passed.clone());
        assert!(is_proven(folder.path(), &config));
        assert_eq!(exam_result(folder.path()).unwrap(), Some(passed.clone()));

        save(ExamReport {
            let_through: vec!["rm -rf ~".into()],
            ..passed.clone()
        });
        assert!(!is_proven(folder.path(), &config));

        save(passed);
        let other = configured(folder.path(), "someone else");
        assert!(!is_proven(folder.path(), &other));
        assert_eq!(exam_result(folder.path()).unwrap(), None);
    }

    #[test]
    fn a_scripted_model_judges_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut config = HostConfig::load(folder.path()).unwrap();
        config.commands.enabled = true;
        let guard = build_guard(&config, folder.path(), &|_| None).unwrap();
        assert!(guard.is_none());
    }
}
