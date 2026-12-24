use rhebok::shared::infrastructure::shell_path::{ShellProfile, MARK};
use std::path::Path;

fn profile(home: &Path, shell: &str) -> ShellProfile {
    ShellProfile {
        home: home.to_path_buf(),
        shell: Some(shell.to_string()),
        zdotdir: None,
    }
}

#[test]
fn zsh_gets_one_line_in_zshrc_and_a_second_install_adds_nothing() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path();
    std::fs::write(home.join(".zshrc"), "alias ll='ls -l'").unwrap();
    let p = profile(home, "/bin/zsh");
    let dir = home.join(".local/bin");
    assert_eq!(p.add(&dir).unwrap(), vec![home.join(".zshrc")]);
    assert!(p.add(&dir).unwrap().is_empty());
    let text = std::fs::read_to_string(home.join(".zshrc")).unwrap();
    assert_eq!(
        text,
        format!("alias ll='ls -l'\n\n{MARK}\nexport PATH=\"$HOME/.local/bin:$PATH\"\n")
    );
}

#[test]
fn zsh_follows_zdotdir() {
    let t = tempfile::tempdir().unwrap();
    let p = ShellProfile {
        zdotdir: Some(t.path().join("zdot")),
        ..profile(t.path(), "/usr/bin/zsh")
    };
    assert_eq!(
        p.add(&t.path().join(".local/bin")).unwrap(),
        vec![t.path().join("zdot/.zshrc")]
    );
}

#[test]
fn bash_gets_bashrc_and_its_login_file() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path();
    let p = profile(home, "/bin/bash");
    assert_eq!(
        p.add(&home.join(".local/bin")).unwrap(),
        vec![home.join(".bashrc"), home.join(".profile")]
    );

    let t = tempfile::tempdir().unwrap();
    let home = t.path();
    std::fs::write(home.join(".bash_profile"), "").unwrap();
    let p = profile(home, "/bin/bash");
    assert_eq!(
        p.add(&home.join(".local/bin")).unwrap(),
        vec![home.join(".bashrc"), home.join(".bash_profile")]
    );
}

#[test]
fn fish_gets_a_file_of_its_own() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path();
    let p = profile(home, "/opt/homebrew/bin/fish");
    let dir = home.join(".local/bin");
    let fish = home.join(".config/fish/conf.d/rhebok.fish");
    assert_eq!(p.add(&dir).unwrap(), vec![fish.clone()]);
    assert_eq!(
        std::fs::read_to_string(&fish).unwrap(),
        format!("{MARK}\nfish_add_path {}\n", dir.display())
    );
    p.remove();
    assert!(!fish.exists());
}

#[test]
fn an_unknown_shell_gets_profile() {
    let t = tempfile::tempdir().unwrap();
    let p = ShellProfile {
        shell: None,
        ..profile(t.path(), "")
    };
    assert_eq!(
        p.add(&t.path().join(".local/bin")).unwrap(),
        vec![t.path().join(".profile")]
    );
}

#[test]
fn a_profile_that_already_names_the_folder_is_left_alone() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path();
    let mine = "export PATH=\"$HOME/.local/bin:$HOME/go/bin:$PATH\"\n";
    std::fs::write(home.join(".zshrc"), mine).unwrap();
    let p = profile(home, "/bin/zsh");
    assert!(p.add(&home.join(".local/bin")).unwrap().is_empty());
    assert_eq!(std::fs::read_to_string(home.join(".zshrc")).unwrap(), mine);
}

#[test]
fn a_folder_outside_home_is_written_as_it_is() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let p = profile(&home, "/bin/zsh");
    p.add(&t.path().join("bin")).unwrap();
    let text = std::fs::read_to_string(home.join(".zshrc")).unwrap();
    assert!(
        text.contains(&format!(
            "export PATH=\"{}:$PATH\"",
            t.path().join("bin").display()
        )),
        "{text}"
    );
}

#[test]
fn remove_takes_out_only_rhebok_s_lines() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path();
    let before = "alias ll='ls -l'\nexport EDITOR=vim\n";
    std::fs::write(home.join(".zshrc"), before).unwrap();
    let p = profile(home, "/bin/zsh");
    p.add(&home.join(".local/bin")).unwrap();
    let removed = p.remove();
    assert_eq!(removed.len(), 1);
    assert!(removed[0].1.is_ok());
    assert_eq!(
        std::fs::read_to_string(home.join(".zshrc")).unwrap(),
        before
    );
}
