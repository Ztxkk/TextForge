//! Optional help with writing. TextForge does not talk to any service itself: it starts a program that the user
//! chose, for example a local language model, and shows what the program answers.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::{io, thread};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Write,
    Rewrite,
    Shorter,
    Longer,
    Formal,
    Casual,
    Summarize,
}

impl Task {
    pub const REWRITE: [Self; 5] = [Self::Rewrite, Self::Shorter, Self::Longer, Self::Formal, Self::Casual];

    pub fn id(self) -> &'static str {
        match self {
            Self::Write => "write",
            Self::Rewrite => "rewrite",
            Self::Shorter => "shorter",
            Self::Longer => "longer",
            Self::Formal => "formal",
            Self::Casual => "casual",
            Self::Summarize => "summarize",
        }
    }

    /// What the program gets on its standard input.
    pub fn prompt(self, text: &str, instruction: &str) -> String {
        let task = match self {
            Self::Write => "Write a text that follows the instruction.",
            Self::Rewrite => "Rewrite the text so that it is clear and free of mistakes. Keep its meaning.",
            Self::Shorter => "Make the text shorter. Keep its meaning and tone.",
            Self::Longer => "Make the text longer and more detailed. Keep its meaning and tone.",
            Self::Formal => "Rewrite the text in a formal tone.",
            Self::Casual => "Rewrite the text in a casual, friendly tone.",
            Self::Summarize => "Summarize the text in a few sentences.",
        };
        let mut prompt = format!("{task} Answer in the language of the text, and only with the result.\n");
        if !instruction.trim().is_empty() {
            prompt += &format!("\nInstruction: {}\n", instruction.trim());
        }
        if !text.is_empty() {
            prompt += &format!("\nText:\n{text}\n");
        }
        prompt
    }
}

#[derive(Default)]
pub struct Progress {
    pub output: String,
    /// `Some` once the program has ended, with an error message if it failed.
    pub finished: Option<Result<(), String>>,
}

pub struct Run {
    pub progress: Arc<Mutex<Progress>>,
    child: Arc<Mutex<Child>>,
}

/// Splits a command line at spaces. Quotes keep parts together.
pub fn split_command(line: &str) -> Vec<String> {
    let (mut parts, mut current, mut quote, mut open) = (Vec::new(), String::new(), None, false);
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => current.push(c),
            None if c == '"' || c == '\'' => (quote, open) = (Some(c), true),
            None if c.is_whitespace() => {
                if open || !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
                open = false;
            }
            None => current.push(c),
        }
    }
    if open || !current.is_empty() {
        parts.push(current);
    }
    parts
}

impl Run {
    pub fn start(command: &str, input: String, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let parts = split_command(command);
        let (program, arguments) =
            parts.split_first().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no command"))?;
        let mut command = Command::new(program);
        command.args(arguments).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let missing = || io::Error::other("the program has no input or output");
        let mut stdin = child.stdin.take().ok_or_else(missing)?;
        let mut stdout = child.stdout.take().ok_or_else(missing)?;
        let mut stderr = child.stderr.take().ok_or_else(missing)?;
        // A program that answers before it has read everything would otherwise block both sides.
        thread::spawn(move || _ = stdin.write_all(input.as_bytes()));
        let errors = thread::spawn(move || {
            let mut text = Vec::new();
            _ = stderr.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
        let run = Self { progress: Arc::default(), child: Arc::new(Mutex::new(child)) };
        let (progress, child) = (run.progress.clone(), run.child.clone());
        thread::spawn(move || {
            let (mut bytes, mut buffer) = (Vec::new(), [0; 4096]);
            while let Ok(n @ 1..) = stdout.read(&mut buffer) {
                bytes.extend_from_slice(&buffer[..n]);
                // A character may be cut at the end of a block.
                let valid = std::str::from_utf8(&bytes).map_or_else(|e| e.valid_up_to(), str::len);
                lock(&progress).output = String::from_utf8_lossy(&bytes[..valid]).into_owned();
                wake();
            }
            let status = lock(&child).wait();
            let message = errors.join().unwrap_or_default();
            let mut progress = lock(&progress);
            progress.output = String::from_utf8_lossy(&bytes).trim().to_owned();
            progress.finished = Some(match status {
                Ok(status) if status.success() => Ok(()),
                Ok(status) => Err(message.lines().last().map_or_else(|| status.to_string(), str::to_owned)),
                Err(error) => Err(error.to_string()),
            });
            drop(progress);
            wake();
        });
        Ok(run)
    }

    pub fn cancel(&self) {
        // While the thread waits for the end of the program it holds the lock, and there is nothing to stop.
        if let Ok(mut child) = self.child.try_lock() {
            _ = child.kill();
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn finish(run: &Run) -> Result<(), String> {
        let start = Instant::now();
        loop {
            if let Some(result) = lock(&run.progress).finished.clone() {
                return result;
            }
            assert!(start.elapsed() < Duration::from_secs(20));
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn command_lines() {
        assert_eq!(split_command(r#" a "b c" 'd "e"' "" f"#), ["a", "b c", "d \"e\"", "", "f"]);
        assert!(split_command("  ").is_empty());
    }

    #[test]
    fn the_program_gets_the_prompt_and_its_answer_is_shown() {
        // Both commands copy their input to their output.
        let command = if cfg!(windows) { "findstr ^" } else { "cat" };
        let prompt = Task::Rewrite.prompt("some text", "be brief");
        let run = Run::start(command, prompt, || {}).unwrap();
        assert_eq!(finish(&run), Ok(()));
        let output = lock(&run.progress).output.clone();
        assert!(output.contains("some text") && output.contains("Instruction: be brief"), "{output}");
    }

    #[test]
    fn failures_are_reported() {
        assert!(Run::start("textforge-no-such-program", String::new(), || {}).is_err());
        let command = if cfg!(windows) { "cmd /c exit 3" } else { "sh -c 'echo broken >&2; exit 3'" };
        assert!(finish(&Run::start(command, String::new(), || {}).unwrap()).is_err());
    }
}
