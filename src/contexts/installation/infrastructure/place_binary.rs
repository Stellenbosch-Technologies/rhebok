use crate::contexts::installation::infrastructure::install::InstallReport;
use crate::shared::infrastructure::install_paths::Paths;
use crate::shared::infrastructure::shell_path;
use anyhow::{anyhow, bail, Context, Result};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub(crate) fn require_the_linked_keg(paths: &Paths, exe: &Path) -> Result<()> {
    let running = exe
        .canonicalize()
        .with_context(|| format!("resolve {}", exe.display()))?;
    match paths.bin.canonicalize() {
        Ok(linked) if linked == running => Ok(()),
        Ok(linked) => bail!(
            "this rhebok is {}, but Homebrew links {} to {}; run `\"{}\" install` instead",
            running.display(),
            paths.bin.display(),
            linked.display(),
            paths.bin.display()
        ),
        Err(e) => bail!(
            "{} does not resolve ({e}); run `brew reinstall rhebok`, then install again",
            paths.bin.display()
        ),
    }
}

pub(crate) fn link_onto_path(paths: &Paths, quiet: bool, r: &mut InstallReport) {
    match link_binary(paths) {
        Ok(Some(link)) => {
            r.lines.push(format!("link:     {}", link.display()));
            if let Some(hint) = path_hint(&link) {
                match paths.shell.as_ref().filter(|_| !quiet) {
                    Some(shell) => put_on_path(shell, &link, hint, r),
                    None => r.warnings.push(hint),
                }
            }
        }
        Ok(None) => r.warnings.push(format!(
            "no directory to link `rhebok` into ({}); add {} to PATH yourself",
            paths
                .link_dirs
                .iter()
                .map(|d| d.display().to_string())
                .collect::<Vec<_>>()
                .join(", "),
            paths.bin.parent().unwrap_or(&paths.root).display()
        )),
        Err(e) => r
            .warnings
            .push(format!("could not link `rhebok` onto PATH: {e:#}")),
    }
}

fn put_on_path(shell: &shell_path::ShellProfile, link: &Path, hint: String, r: &mut InstallReport) {
    let Some(dir) = link.parent() else {
        r.warnings.push(hint);
        return;
    };
    let export = format!("export PATH=\"{}:$PATH\"", dir.display());
    match shell.add(dir) {
        Ok(written) if !written.is_empty() => r.lines.push(format!(
            "path:     added {} to PATH in {}; open a new terminal to use `rhebok`, or run: {export}",
            dir.display(),
            written
                .iter()
                .map(|f| f.display().to_string())
                .collect::<Vec<_>>()
                .join(" and ")
        )),
        Ok(_) => r.lines.push(format!(
            "path:     {} already puts {} on PATH; open a new terminal to use `rhebok`, or run: {export}",
            shell
                .files()
                .iter()
                .map(|f| f.display().to_string())
                .collect::<Vec<_>>()
                .join(" and "),
            dir.display()
        )),
        Err(e) => r.warnings.push(format!("{hint}\n    ({e:#})")),
    }
}

pub(crate) fn retire_self_installed_binary(paths: &Paths, r: &mut InstallReport) {
    let own_dir = paths.root.join("bin");
    let own = own_dir.join("rhebok");
    for dir in &paths.link_dirs {
        let link = dir.join("rhebok");
        if std::fs::read_link(&link).is_ok_and(|target| target == own)
            && std::fs::remove_file(&link).is_ok()
        {
            r.lines
                .push(format!("link:     removed {}", link.display()));
        }
    }
    if own.is_file() {
        match std::fs::remove_file(&own) {
            Ok(()) => r.lines.push(format!(
                "binary:   removed {}, the copy from before Homebrew installed rhebok",
                own.display()
            )),
            Err(e) => {
                r.warnings
                    .push(format!("could not remove {}: {e}", own.display()));
                return;
            }
        }
    }
    let _ = std::fs::remove_dir(&own_dir);
}

pub fn place_binary(paths: &Paths, exe: &Path) -> Result<bool> {
    if let (Ok(a), Ok(b)) = (exe.canonicalize(), paths.bin.canonicalize()) {
        if a == b {
            return Ok(false);
        }
    }
    std::fs::create_dir_all(&paths.tmp)
        .with_context(|| format!("create {}", paths.tmp.display()))?;
    if let Some(bin_dir) = paths.bin.parent() {
        std::fs::create_dir_all(bin_dir)
            .with_context(|| format!("create {}", bin_dir.display()))?;
    }
    let staged = paths.tmp.join(format!("rhebok-{}", std::process::id()));
    std::fs::copy(exe, &staged)
        .with_context(|| format!("copy {} to {}", exe.display(), staged.display()))?;
    std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
        .with_context(|| format!("set permissions on {}", staged.display()))?;
    match std::fs::remove_file(&paths.bin) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(anyhow!("unlink {}: {e}", paths.bin.display())),
    }
    std::fs::rename(&staged, &paths.bin)
        .with_context(|| format!("rename {} to {}", staged.display(), paths.bin.display()))?;
    Ok(true)
}

pub fn link_binary(paths: &Paths) -> Result<Option<PathBuf>> {
    for dir in &paths.link_dirs {
        let is_usr_local = dir == Path::new("/usr/local/bin");
        if !dir.is_dir() {
            if is_usr_local {
                continue;
            }
            if std::fs::create_dir_all(dir).is_err() {
                continue;
            }
        }
        let link = dir.join("rhebok");
        if let Ok(target) = std::fs::read_link(&link) {
            if target == paths.bin {
                return Ok(Some(link));
            }
        }
        if link.symlink_metadata().is_ok() && std::fs::remove_file(&link).is_err() {
            continue;
        }
        match std::os::unix::fs::symlink(&paths.bin, &link) {
            Ok(()) => return Ok(Some(link)),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => continue,
            Err(e) => {
                return Err(anyhow!(
                    "symlink {} -> {}: {e}",
                    link.display(),
                    paths.bin.display()
                ))
            }
        }
    }
    Ok(None)
}

pub fn prove_placed_binary(paths: &Paths, version: &str) -> Result<()> {
    let out = std::process::Command::new(&paths.bin)
        .arg("--version")
        .output()
        .with_context(|| format!("{} will not execute on this machine", paths.bin.display()))?;
    let got = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let want = format!("rhebok {version}");
    if !out.status.success() || got != want {
        bail!(
            "{} reports `{}`, expected `{}`{}",
            paths.bin.display(),
            got,
            want,
            if out.status.success() {
                ""
            } else {
                " (and exited non-zero)"
            }
        );
    }
    Ok(())
}

pub fn path_hint(link: &Path) -> Option<String> {
    let dir = link.parent()?;
    let on_path = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d == dir))
        .unwrap_or(false);
    (!on_path).then(|| {
        format!(
            "{} is not on PATH; add this to your shell profile:\n    export PATH=\"{}:$PATH\"",
            dir.display(),
            dir.display()
        )
    })
}
