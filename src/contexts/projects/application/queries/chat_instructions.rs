use crate::contexts::projects::infrastructure::resolve_project::all_projects;
use crate::shared::domain::config;
use anyhow::Result;

pub fn chat_instructions(cfg: &config::Config, name: &str) -> Result<String> {
    let projects = all_projects(cfg);
    let project = projects.get(name).ok_or_else(|| {
        anyhow::anyhow!("`{name}` is not a project; `rhebok project list` shows them")
    })?;
    let root = project
        .roots
        .first()
        .map(|r| config::Config::expand_tilde_path(r))
        .ok_or_else(|| anyhow::anyhow!("project `{name}` has no roots to name it by"))?;
    Ok(format!(
        "Before you answer each of my messages, call the rhebok tool `rhebok_get_context` with \
`message` set to my message exactly as I wrote it and `cwd` set to \"{root}\". \
That selects my rhebok project `{name}`, so the answer only draws on that project's notes \
and memories.\n\
\n\
If the result's `block` is not null, treat it as context from my own notes: use it where \
it is relevant and name the notes you used. If `block` is null, answer normally and do \
not mention rhebok. If `notes` is not empty, tell me its first line in one sentence, \
because it means rhebok could not search properly.\n\
\n\
Skip the call for messages that are only a greeting or a thank-you.\n",
        root = root.display()
    ))
}
