use crate::failure::Failure;
use crate::frames;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

#[derive(Clone)]
pub struct Output(mpsc::UnboundedSender<Value>);

impl Output {
    pub fn to_stdout() -> Self {
        let (sender, mut receiver) = mpsc::unbounded_channel::<Value>();
        tokio::spawn(async move {
            let mut writer = tokio::io::stdout();
            while let Some(value) = receiver.recv().await {
                if writer
                    .write_all(frames::to_line(&value).as_bytes())
                    .await
                    .is_err()
                {
                    break;
                }
                let _ = writer.flush().await;
            }
        });
        Output(sender)
    }

    pub fn event(&self, event: &str, params: Value) {
        let _ = self.0.send(json!({ "event": event, "params": params }));
    }

    pub fn reply(&self, id: u64, outcome: Result<Value, Failure>) {
        let _ = self.0.send(match outcome {
            Ok(result) => json!({ "id": id, "result": result }),
            Err(failure) => json!({ "id": id, "error": failure.to_value() }),
        });
    }
}
