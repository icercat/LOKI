//! Joins an adapter's own methods to core's interface. SQLite's are plain
//! functions and PostgreSQL's are async, which is the only difference.

macro_rules! adapter {
    ($adapter:ty $(, $revision:ident)?; $($wait:tt)*) => {
        #[async_trait::async_trait]
        impl loki_core::Store for $adapter {
            $(fn external_revision(&self) -> Option<u64> {
                self.$revision()
            })?
            async fn claim(&self) -> Result<(), loki_core::StoreError> {
                Ok(<$adapter>::claim(self)$($wait)*?)
            }
            async fn release(&self) {
                <$adapter>::release(self)$($wait)*;
            }
            async fn create_conversation(&self) -> Result<loki_protocol::Conversation, loki_core::StoreError> {
                Ok(<$adapter>::create_conversation(self)$($wait)*?)
            }
            async fn append_remark(&self, id: &str, device: &str, line: &str) -> Result<loki_core::store::Accepted, loki_core::StoreError> {
                Ok(<$adapter>::append_remark(self, id, device, line)$($wait)*?)
            }
            async fn conversation(&self, id: &str) -> Result<loki_protocol::Conversation, loki_core::StoreError> {
                Ok(<$adapter>::conversation(self, id)$($wait)*?)
            }
            async fn conversations(&self) -> Result<Vec<loki_protocol::Conversation>, loki_core::StoreError> {
                Ok(<$adapter>::conversations(self)$($wait)*?)
            }
            async fn delete_conversation(&self, id: &str) -> Result<(), loki_core::StoreError> {
                Ok(<$adapter>::delete_conversation(self, id)$($wait)*?)
            }
            async fn accept_turn(&self, new: &loki_core::store::NewTurn<'_>) -> Result<loki_core::store::Accepted, loki_core::StoreError> {
                Ok(<$adapter>::accept_turn(self, new)$($wait)*?)
            }
            async fn accept_retry(&self, turn_id: &str, retry_of: &str, device: &str) -> Result<loki_core::store::Accepted, loki_core::StoreError> {
                Ok(<$adapter>::accept_retry(self, turn_id, retry_of, device)$($wait)*?)
            }
            async fn turn(&self, id: &str) -> Result<loki_protocol::TurnView, loki_core::StoreError> {
                Ok(<$adapter>::turn(self, id)$($wait)*?)
            }
            async fn turns(&self, conversation_id: &str) -> Result<Vec<loki_protocol::TurnView>, loki_core::StoreError> {
                Ok(<$adapter>::turns(self, conversation_id)$($wait)*?)
            }
            async fn next_queued(&self, conversation_id: &str) -> Result<Option<loki_protocol::TurnView>, loki_core::StoreError> {
                Ok(<$adapter>::next_queued(self, conversation_id)$($wait)*?)
            }
            async fn unfinished(&self) -> Result<Vec<loki_protocol::TurnView>, loki_core::StoreError> {
                Ok(<$adapter>::unfinished(self)$($wait)*?)
            }
            async fn set_status(&self, turn_id: &str, status: loki_protocol::TurnStatus) -> Result<(), loki_core::StoreError> {
                Ok(<$adapter>::set_status(self, turn_id, status)$($wait)*?)
            }
            async fn save_partial(&self, turn_id: &str, text: &str) -> Result<(), loki_core::StoreError> {
                Ok(<$adapter>::save_partial(self, turn_id, text)$($wait)*?)
            }
            async fn finish_turn(&self, turn_id: &str, outcome: &loki_core::store::Outcome<'_>, last_step: loki_protocol::StepDetail) -> Result<(loki_protocol::TurnView, loki_protocol::TraceStep), loki_core::StoreError> {
                Ok(<$adapter>::finish_turn(self, turn_id, outcome, last_step)$($wait)*?)
            }
            async fn add_step(&self, turn: &loki_protocol::TurnView, detail: loki_protocol::StepDetail) -> Result<loki_protocol::TraceStep, loki_core::StoreError> {
                Ok(<$adapter>::add_step(self, turn, detail)$($wait)*?)
            }
            async fn trace(&self, turn_id: &str) -> Result<Vec<loki_protocol::TraceStep>, loki_core::StoreError> {
                Ok(<$adapter>::trace(self, turn_id)$($wait)*?)
            }
            async fn history_before(&self, conversation_id: &str, position: u32) -> Result<Vec<loki_core::slots::StoredMessage>, loki_core::StoreError> {
                Ok(<$adapter>::history_before(self, conversation_id, position)$($wait)*?)
            }
            async fn knowledge(&self) -> Result<Vec<loki_core::store::Knowledge>, loki_core::StoreError> {
                Ok(<$adapter>::knowledge(self)$($wait)*?)
            }
            async fn add_knowledge(&self, source: &str, texts: &[String]) -> Result<usize, loki_core::StoreError> {
                Ok(<$adapter>::add_knowledge(self, source, texts)$($wait)*?)
            }
            async fn remove_knowledge(&self, id: &str) -> Result<bool, loki_core::StoreError> {
                Ok(<$adapter>::remove_knowledge(self, id)$($wait)*?)
            }
            async fn move_to_knowledge(&self, memory_id: &str, source: &str) -> Result<bool, loki_core::StoreError> {
                Ok(<$adapter>::move_to_knowledge(self, memory_id, source)$($wait)*?)
            }
            async fn seed_knowledge(&self, groups: &[(String, Vec<String>)]) -> Result<(), loki_core::StoreError> {
                Ok(<$adapter>::seed_knowledge(self, groups)$($wait)*?)
            }
            async fn add_memory(&self, new: &loki_core::store::NewMemory<'_>) -> Result<Option<loki_core::store::StoredMemory>, loki_core::StoreError> {
                Ok(<$adapter>::add_memory(self, new)$($wait)*?)
            }
            async fn memories(&self) -> Result<Vec<loki_core::store::StoredMemory>, loki_core::StoreError> {
                Ok(<$adapter>::memories(self)$($wait)*?)
            }
            async fn set_vector(&self, id: &str, vector: loki_core::store::Vector<'_>) -> Result<(), loki_core::StoreError> {
                Ok(<$adapter>::set_vector(self, id, vector)$($wait)*?)
            }
            async fn delete_memory(&self, id: &str) -> Result<(), loki_core::StoreError> {
                Ok(<$adapter>::delete_memory(self, id)$($wait)*?)
            }
            async fn unremembered(&self, limit: u32, include_remarks: bool) -> Result<Vec<loki_protocol::TurnView>, loki_core::StoreError> {
                Ok(<$adapter>::unremembered(self, limit, include_remarks)$($wait)*?)
            }
            async fn last_dream(&self) -> Result<Option<loki_core::store::LastDream>, loki_core::StoreError> {
                Ok(<$adapter>::last_dream(self)$($wait)*?)
            }
            async fn said_since(&self, since: i64, limit: u32) -> Result<Vec<loki_core::store::Said>, loki_core::StoreError> {
                Ok(<$adapter>::said_since(self, since, limit)$($wait)*?)
            }
            async fn kept_apart(&self) -> Result<Vec<(String, String)>, loki_core::StoreError> {
                Ok(<$adapter>::kept_apart(self)$($wait)*?)
            }
            async fn save_dream(&self, heard_until: i64, changes: &[loki_core::store::NewChange]) -> Result<loki_protocol::DreamReport, loki_core::StoreError> {
                Ok(<$adapter>::save_dream(self, heard_until, changes)$($wait)*?)
            }
            async fn dream_changes(&self, limit: u32) -> Result<Vec<loki_protocol::DreamChange>, loki_core::StoreError> {
                Ok(<$adapter>::dream_changes(self, limit)$($wait)*?)
            }
            async fn undo_change(&self, id: &str) -> Result<(), loki_core::StoreError> {
                Ok(<$adapter>::undo_change(self, id)$($wait)*?)
            }
            async fn add_device(&self, name: &str) -> Result<(loki_protocol::Device, String), loki_core::StoreError> {
                Ok(<$adapter>::add_device(self, name)$($wait)*?)
            }
            async fn devices(&self) -> Result<Vec<loki_protocol::Device>, loki_core::StoreError> {
                Ok(<$adapter>::devices(self)$($wait)*?)
            }
            async fn authenticate(&self, token: &str) -> Result<Option<loki_protocol::Device>, loki_core::StoreError> {
                Ok(<$adapter>::authenticate(self, token)$($wait)*?)
            }
            async fn device_is_active(&self, id: &str) -> Result<bool, loki_core::StoreError> {
                Ok(<$adapter>::device_is_active(self, id)$($wait)*?)
            }
            async fn revoke_device(&self, id: &str) -> Result<(), loki_core::StoreError> {
                Ok(<$adapter>::revoke_device(self, id)$($wait)*?)
            }
        }
    };
}
