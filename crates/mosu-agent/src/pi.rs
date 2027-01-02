//! One isolated Pi runtime per turn. No filesystem, network or process APIs in JS.
//! Dropping the receiver or the outstanding reply unblocks the worker.
use rquickjs::{Context, Function, Runtime};
use serde::Deserialize;
use serde_json::Value;
use std::sync::mpsc as sync;
use tokio::sync::mpsc;

#[async_trait::async_trait]
pub trait HostTools: Send + Sync {
    fn definitions(&self) -> Vec<crate::ToolDefinition>;
    fn instructions(&self) -> String;
    async fn execute(
        &self,
        call: &crate::LlmToolCall,
        cancel: &crate::CancellationHandle,
        scope: Option<&mosu_ai::Scope>,
    ) -> Result<Value, String>;
}

#[derive(Deserialize)]
pub(crate) struct Request {
    pub op: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub args: Value,
}
type Exchange = (Request, sync::Sender<String>);
pub(crate) fn start(config: Value) -> mpsc::UnboundedReceiver<Exchange> {
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::task::spawn_blocking(move || {
        if let Err(error) = run(config.to_string(), tx.clone()) {
            let _ = tx.send((
                Request {
                    op: "error".into(),
                    id: String::new(),
                    args: Value::String(error),
                },
                sync::channel().0,
            ));
        }
    });
    rx
}

fn run(config: String, tx: mpsc::UnboundedSender<Exchange>) -> Result<(), String> {
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    rt.set_memory_limit(96 * 1024 * 1024);
    rt.set_max_stack_size(1024 * 1024);
    let context = Context::full(&rt).map_err(|e| e.to_string())?;
    context
        .with(|ctx| -> rquickjs::Result<()> {
            let host = Function::new(ctx.clone(), move |input: String| -> String {
                let Ok(request) = serde_json::from_str(&input) else {
                    return String::new();
                };
                let (reply, wait) = sync::channel();
                if tx.send((request, reply)).is_err() {
                    return String::new();
                }
                wait.recv().unwrap_or_default()
            })?;
            ctx.globals().set("mosu", host)?;
            ctx.eval::<(), _>(include_str!("../pi/kernel.js"))?;
            ctx.globals()
                .get::<_, Function>("start")?
                .call::<_, ()>((config,))
        })
        .map_err(|e| e.to_string())?;
    context.with(|ctx| ctx.drain_jobs().map_err(|e| e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn embedded_pi_validates_before_dispatch_and_finishes_without_a_webview() {
        let mut pi = start(json!({"question":"hello","model":"fixture","tools":[
            {"name":"read","description":"fixture","parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}
        ]}));
        let (first, reply) = pi.recv().await.unwrap();
        assert_eq!(first.op, "next");
        reply
            .send(
                json!({"text":"","calls":[
                    {"name":"read","id":"bad","arguments":{}},
                    {"name":"read","id":"good","arguments":{"path":"."}}
                ]})
                .to_string(),
            )
            .unwrap();
        let (bad, reply) = pi.recv().await.unwrap();
        assert_eq!((bad.op.as_str(), bad.id.as_str()), ("result", "bad"));
        assert_eq!(bad.args["failed"], true);
        reply.send("null".into()).unwrap();
        let (good, reply) = pi.recv().await.unwrap();
        assert_eq!((good.op.as_str(), good.id.as_str()), ("tool", "good"));
        assert_eq!(good.args["path"], ".");
        reply
            .send(json!({"data":"ok","failed":false}).to_string())
            .unwrap();
        let (result, reply) = pi.recv().await.unwrap();
        assert_eq!(result.op, "result");
        assert_eq!(result.args["failed"], false);
        reply.send("null".into()).unwrap();
        let (next, reply) = pi.recv().await.unwrap();
        assert_eq!(next.op, "next");
        reply
            .send(json!({"text":"done","calls":[]}).to_string())
            .unwrap();
        let (done, reply) = pi.recv().await.unwrap();
        assert_eq!(done.op, "done");
        assert_eq!(done.args, "done");
        reply.send("null".into()).unwrap();
        assert!(pi.recv().await.is_none());
    }
}
