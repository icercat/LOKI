use async_trait::async_trait;
use chrono::Local;
use loki_core::slots::{Tool, ToolError, ToolOutput, ToolSpec};
use serde_json::Value;

pub(super) struct CurrentTime;

#[async_trait]
impl Tool for CurrentTime {
    fn spec(&self) -> Option<ToolSpec> {
        super::spec(
            "current_time",
            "Tells the date, weekday, time and time zone where the user's computer is.",
            &[],
        )
    }

    async fn call(&self, _: Value) -> Result<ToolOutput, ToolError> {
        let now = Local::now();
        Ok(now.format("%Y-%m-%d %A %H:%M (UTC%:z)").to_string().into())
    }
}
