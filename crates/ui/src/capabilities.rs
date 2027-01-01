use std::io::IsTerminal;

/// The environment inputs that decide what the terminal can do. Kept as a
/// value so tests never race on the process environment.
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub tty: bool,
    pub ci: Option<String>,
    pub term: Option<String>,
    pub no_color: bool,
    pub force_color: bool,
}

impl Env {
    pub fn current() -> Self {
        Self {
            tty: std::io::stdout().is_terminal() && std::io::stdin().is_terminal(),
            ci: std::env::var("CI").ok(),
            term: std::env::var("TERM").ok(),
            no_color: std::env::var_os("NO_COLOR").is_some(),
            force_color: std::env::var_os("FORCE_COLOR").is_some(),
        }
    }
}

/// Two separate questions: whether SGR is rendered, and whether the screen may
/// be rewritten. A CI runner with a PTY can have colour without animation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub color: bool,
    pub animation: bool,
}

impl Capabilities {
    pub fn detect() -> Self {
        Self::from_env(&Env::current())
    }

    pub fn from_env(env: &Env) -> Self {
        let dumb = env
            .term
            .as_deref()
            .is_none_or(|term| term.is_empty() || matches!(term, "dumb" | "unknown"));
        let ci = env.ci.as_deref().is_some_and(|ci| {
            !ci.is_empty() && !ci.eq_ignore_ascii_case("0") && !ci.eq_ignore_ascii_case("false")
        });

        Self {
            color: !env.no_color && !dumb && (env.force_color || env.tty),
            animation: env.tty && !ci && !dumb,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(tty: bool) -> Env {
        Env {
            tty,
            term: Some("xterm-256color".to_string()),
            ..Env::default()
        }
    }

    #[test]
    fn a_plain_pipe_gets_no_animation_even_when_it_has_colour() {
        let mut env = env(false);
        env.force_color = true;
        let capabilities = Capabilities::from_env(&env);

        assert!(capabilities.color);
        assert!(!capabilities.animation);
    }

    #[test]
    fn ci_keeps_colour_but_drops_animation() {
        let mut env = env(true);
        env.ci = Some("true".to_string());
        let capabilities = Capabilities::from_env(&env);

        assert!(capabilities.color);
        assert!(!capabilities.animation);
    }

    #[test]
    fn no_color_wins_over_a_tty() {
        let mut env = env(true);
        env.no_color = true;
        let capabilities = Capabilities::from_env(&env);

        assert!(!capabilities.color);
        assert!(capabilities.animation);
    }

    #[test]
    fn a_dumb_terminal_gets_neither() {
        let mut env = env(true);
        env.term = Some("dumb".to_string());
        let capabilities = Capabilities::from_env(&env);

        assert!(!capabilities.color);
        assert!(!capabilities.animation);
    }
}
