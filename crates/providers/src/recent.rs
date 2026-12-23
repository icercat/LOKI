use async_trait::async_trait;
use loki_core::slots::{
    BuiltContext, ContextBuilder, ContextError, ContextInput, ModelMessage, Role, TokenCounter,
};

/// Role markers and separators around each message.
const MESSAGE_OVERHEAD: u32 = 4;

/// Fills the budget with whole messages, newest first.
pub struct RecentMessages {
    counter: Box<dyn TokenCounter>,
}

impl RecentMessages {
    pub fn new(counter: Box<dyn TokenCounter>) -> Self {
        Self { counter }
    }

    fn cost(&self, text: &str) -> u32 {
        self.counter.count(text).saturating_add(MESSAGE_OVERHEAD)
    }
}

#[async_trait]
impl ContextBuilder for RecentMessages {
    async fn build(&self, input: ContextInput) -> Result<BuiltContext, ContextError> {
        let required = self
            .cost(&input.system_prompt)
            .saturating_add(self.cost(&input.user_message));
        if required > input.budget_tokens {
            return Err(ContextError::MessageTooLong {
                estimated: required,
                budget: input.budget_tokens,
            });
        }

        let mut used = required;
        let mut first = input.history.len();
        for (index, message) in input.history.iter().enumerate().rev() {
            let total = used.saturating_add(self.cost(&message.content));
            if total > input.budget_tokens {
                break;
            }
            used = total;
            first = index;
        }
        // A reply without the message it answers only confuses the model.
        while let Some(message) = input.history.get(first) {
            if message.role != Role::Assistant {
                break;
            }
            used -= self.cost(&message.content);
            first += 1;
        }

        let kept = &input.history[first..];
        let system = ModelMessage {
            role: Role::System,
            content: input.system_prompt,
        };
        let user = ModelMessage {
            role: Role::User,
            content: input.user_message,
        };
        let history = kept.iter().map(|message| ModelMessage {
            role: message.role,
            content: message.content.clone(),
        });
        Ok(BuiltContext {
            messages: std::iter::once(system)
                .chain(history)
                .chain(std::iter::once(user))
                .collect(),
            included: kept.iter().map(|message| message.id.clone()).collect(),
            omitted: first as u32,
            estimated_tokens: used,
        })
    }
}
