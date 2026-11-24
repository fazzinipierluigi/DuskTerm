//! Ported from Tabby's `tabby-auto-sudo-password/test/promptMatcher.test.ts` (MIT).
#![allow(clippy::unwrap_used)]

use dt_mod_auto_sudo::SudoPromptMatcher;

#[test]
fn recognizes_every_byte_split() {
    for (prompt, user) in [
        ("[sudo] password for test: ", "test"),
        ("[sudo] Mot de passe de élève : ", "élève"),
        ("[sudo] 用户 的密码：", "用户"),
        ("[sudo: authenticate] Password: ", ""),
    ] {
        let bytes = prompt.as_bytes();
        for split in 1..bytes.len() {
            // A prompt complete before its trailing space may match in the first part.
            let mut matcher = SudoPromptMatcher::default();
            let found: Vec<String> = [&bytes[..split], &bytes[split..]]
                .into_iter()
                .filter_map(|part| matcher.push(part))
                .collect();
            assert_eq!(found, vec![user.to_owned()], "{prompt} at {split}");
        }
    }
}

#[test]
fn one_byte_fragments_match_once() {
    let mut matcher = SudoPromptMatcher::default();
    let found: Vec<String> = b"[sudo] password for test: "
        .iter()
        .filter_map(|byte| matcher.push(&[*byte]))
        .collect();
    assert_eq!(found, vec!["test".to_owned()]);
    assert_eq!(matcher.push(b"   "), None);
}

#[test]
fn only_the_current_line_matches() {
    let mut matcher = SudoPromptMatcher::default();
    assert_eq!(
        matcher.push(b"[sudo] password for old: \nnormal output"),
        None
    );
    assert_eq!(
        matcher.push(b"\r[sudo] password for new: ").as_deref(),
        Some("new")
    );
}

#[test]
fn long_lines_are_dropped_until_the_next_newline() {
    let mut matcher = SudoPromptMatcher::default();
    assert_eq!(matcher.push(&vec![b'x'; 1 << 20]), None);
    assert_eq!(matcher.push(b"[sudo] password for test: "), None);
    assert_eq!(
        matcher.push(b"\n[sudo] password for test: ").as_deref(),
        Some("test")
    );
}

#[test]
fn reset_stops_a_prompt_spanning_input() {
    let mut matcher = SudoPromptMatcher::default();
    assert_eq!(matcher.push(b"[sudo] password for "), None);
    matcher.reset();
    assert_eq!(matcher.push(b"test: "), None);
}

#[test]
fn every_language_matches() {
    for (prompt, user) in [
        ("[sudo] Passwort für anna: ", "anna"),
        ("[sudo] contraseña para ana: ", "ana"),
        ("[sudo] senha para joao: ", "joao"),
        ("[sudo] password di mario: ", "mario"),
        ("[sudo] 使用者 的密碼：", "使用者"),
        ("[sudo] taro のパスワード:", "taro"),
        ("[sudo] kim 암호:", "kim"),
        ("[sudo] пароль для ivan: ", "ivan"),
        ("[sudo] hasło użytkownika jan: ", "jan"),
        ("[sudo] ali için parola: ", "ali"),
        ("[sudo] heslo pro petr: ", "petr"),
        ("[sudo] lösenord för sven: ", "sven"),
        ("[sudo] adgangskode for lars: ", "lars"),
        ("[sudo] kata sandi untuk budi: ", "budi"),
        ("[sudo] пароль до taras: ", "taras"),
        ("[sudo] lozinka za ivo: ", "ivo"),
    ] {
        let mut matcher = SudoPromptMatcher::default();
        assert_eq!(
            matcher.push(prompt.as_bytes()).as_deref(),
            Some(user),
            "{prompt}"
        );
    }
}

#[test]
fn ordinary_output_never_matches() {
    let mut matcher = SudoPromptMatcher::default();
    assert_eq!(matcher.push(b"password for test: "), None);
    assert_eq!(matcher.push(b"\necho [sudo] password for test: done"), None);
}
