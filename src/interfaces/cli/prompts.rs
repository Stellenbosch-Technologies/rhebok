use crate::contexts::embedding::source;
use crate::contexts::installation;

pub fn confirm(question: &str, default_yes: bool) -> bool {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        return false;
    }
    eprint!(
        "? {question} {} ",
        if default_yes { "[Y/n]" } else { "[y/N]" }
    );
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return false;
    }
    installation::answer_is_yes(&line, default_yes)
}

pub fn choose_embedding_model() -> source::ModelSource {
    use crate::contexts::embedding::choice::CHOICES;
    use crate::contexts::embedding::source::{parse, ModelSource};
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        return ModelSource::Preset(&CHOICES[0]);
    }
    eprintln!("? which embedding model should rhebok use?");
    for (i, c) in CHOICES.iter().enumerate() {
        eprintln!("  {}) {} ({}): {}", i + 1, c.label, c.size, c.summary);
    }
    eprintln!(
        "  or paste an Ollama model name, a model page on ollama.com or huggingface.co, or the \
         URL of an OpenAI-compatible embedding server such as http://localhost:1234"
    );
    loop {
        eprint!("  choose [1] ");
        let mut line = String::new();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => return ModelSource::Preset(&CHOICES[0]),
            Ok(_) => {}
        }
        match parse(&line) {
            Ok(source) => return source,
            Err(e) => eprintln!("  {e:#}"),
        }
    }
}

pub fn read_secret(question: &str) -> Option<String> {
    eprint!("? {question} ");
    let fd = libc::STDIN_FILENO;
    let mut term = std::mem::MaybeUninit::<libc::termios>::uninit();
    let original = (unsafe { libc::tcgetattr(fd, term.as_mut_ptr()) } == 0)
        .then(|| unsafe { term.assume_init() });
    if let Some(original) = original {
        let mut hidden = original;
        hidden.c_lflag &= !libc::ECHO;
        unsafe { libc::tcsetattr(fd, libc::TCSANOW, &hidden) };
    }
    let mut line = String::new();
    let read = std::io::stdin().read_line(&mut line);
    if let Some(original) = original {
        unsafe { libc::tcsetattr(fd, libc::TCSANOW, &original) };
    }
    eprintln!();
    read.ok()?;
    Some(line.trim().to_string()).filter(|t| !t.is_empty())
}
