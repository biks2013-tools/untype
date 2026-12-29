//! The meeting assistant itself: an agent that reads the transcript and the
//! attachments of a meeting and answers the user's questions. untype runs it
//! as a helper process, its own program with the word `meeting-agent`, so
//! that nothing that goes wrong here can stop the push-to-talk:
//!
//!   untype meeting-agent catalog   prints the providers and their models as JSON
//!   untype meeting-agent serve     JSON lines: requests on stdin, events on stdout
//!
//! `crate::meeting_assistant` is the other end. This is not a port: it takes
//! the place of the TypeScript agent that the Swift app runs on Node.js, with
//! the same requests, events, tools and words.
//!
//! The loop of model and tools, the providers and the file of a conversation
//! are those of Agent-RustLib, the user's own library; here are the meeting,
//! what the model can read of it, and what the window is told.
//!
//! Its settings come from the environment, none has a default:
//!   UNTYPE_AGENT_HOME          where the conversations are kept
//!   UNTYPE_AGENT_LLM_PROVIDER  anthropic, azure-anthropic, azure, google, openai
//!   UNTYPE_AGENT_LLM_MODEL     a model of that provider
//! and the provider's own variables (`catalog.rs`).

pub mod catalog;
pub mod conversation;
pub mod images;
pub mod meeting_files;
pub mod office;
mod serve;
pub mod tools;

/// The first argument of the helper process.
pub const COMMAND: &str = "meeting-agent";

/// Runs the helper; the exit status. `arguments` are those after `COMMAND`.
pub fn main(arguments: &[String]) -> i32 {
    let environment = |name: &str| std::env::var(name).ok();
    let result = match arguments {
        [command] if command == "catalog" => {
            println!("{}", catalog::listing(&environment));
            Ok(())
        }
        [command] if command == "serve" => serve::serve(&environment),
        _ => Err(format!("usage: untype {COMMAND} catalog | serve")),
    };
    match result {
        Ok(()) => 0,
        Err(message) => {
            serve::emit(&serde_json::json!({"type": "fatal", "message": message}));
            1
        }
    }
}
