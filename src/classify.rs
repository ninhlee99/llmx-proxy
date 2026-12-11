//! Cheap, offline task-difficulty classifier (no model call, no latency).

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Easy,
    Medium,
    Hard,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Easy => "easy",
            Tier::Medium => "medium",
            Tier::Hard => "hard",
        }
    }
    pub fn parse(s: &str) -> Option<Tier> {
        match s.to_ascii_lowercase().as_str() {
            "easy" | "low" => Some(Tier::Easy),
            "medium" | "med" | "normal" => Some(Tier::Medium),
            "hard" | "high" => Some(Tier::Hard),
            _ => None,
        }
    }
    /// Tier implied by a Claude model name the user picked with /model.
    pub fn from_model(model: &str) -> Tier {
        let m = model.to_ascii_lowercase();
        if m.contains("haiku") || m.contains("flash") || m.contains("mini") {
            Tier::Easy
        } else if m.contains("opus") || m.contains("fable") {
            Tier::Hard
        } else {
            Tier::Medium
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Verdict {
    pub tier: Tier,
    pub score: i32,
    pub reasons: Vec<String>,
}

const HARD: &[&str] = &[
    "architect", "architecture", "refactor", "migrate", "migration", "design", "redesign", "concurren",
    "race condition", "deadlock", "security", "vulnerab", "performance", "optimi", "distributed",
    "debug", "root cause", "memory leak", "algorithm", "proof", "multi-step", "end-to-end", "e2e",
    "whole codebase", "entire", "toàn bộ", "kiến trúc", "tối ưu", "thiết kế", "bảo mật", "phức tạp",
    "di chuyển", "tái cấu trúc", "điều tra", "nguyên nhân",
];
const EASY: &[&str] = &[
    "typo", "rename", "format", "lint", "comment", "docstring", "explain", "what is", "what does",
    "translate", "summar", "list ", "show ", "print", "bump", "version", "readme", "giải thích",
    "là gì", "dịch", "tóm tắt", "đổi tên", "sửa chính tả", "liệt kê",
];

pub fn classify(prompt: &str) -> Verdict {
    let p = prompt.to_lowercase();
    let mut score = 0i32;
    let mut reasons = vec![];

    let len = p.chars().count();
    if len > 2000 {
        score += 3;
        reasons.push(format!("long prompt ({len} chars)"));
    } else if len > 600 {
        score += 1;
        reasons.push("medium-length prompt".into());
    }

    let hard: Vec<_> = HARD.iter().filter(|k| p.contains(*k)).collect();
    if !hard.is_empty() {
        score += 2 * hard.len().min(3) as i32;
        reasons.push(format!("hard keywords: {}", hard.iter().take(3).map(|s| s.trim()).collect::<Vec<_>>().join(", ")));
    }
    let easy: Vec<_> = EASY.iter().filter(|k| p.contains(*k)).collect();
    if !easy.is_empty() {
        score -= 2 * easy.len().min(2) as i32;
        reasons.push(format!("easy keywords: {}", easy.iter().take(3).map(|s| s.trim()).collect::<Vec<_>>().join(", ")));
    }

    let files = p.split_whitespace().filter(|w| looks_like_path(w)).count();
    if files >= 4 {
        score += 2;
        reasons.push(format!("{files} files referenced"));
    }
    let fences = p.matches("```").count() / 2;
    if fences >= 2 {
        score += 1;
        reasons.push("several code blocks".into());
    }
    let steps = p.lines().filter(|l| {
        let t = l.trim_start();
        t.starts_with("- ") || t.starts_with("* ") || t.chars().next().is_some_and(|c| c.is_ascii_digit()) && t.contains('.')
    }).count();
    if steps >= 5 {
        score += 2;
        reasons.push(format!("{steps} listed steps"));
    }

    let tier = if score >= 4 {
        Tier::Hard
    } else if score <= -2 {
        Tier::Easy
    } else {
        Tier::Medium
    };
    Verdict { tier, score, reasons }
}

fn looks_like_path(w: &str) -> bool {
    let w = w.trim_matches(|c: char| "`'\"(),:".contains(c));
    (w.contains('/') || w.contains('.'))
        && [".rs", ".ts", ".tsx", ".js", ".py", ".go", ".java", ".kt", ".swift", ".rb", ".php", ".cs", ".cpp", ".c", ".h", ".sql", ".toml", ".yaml", ".yml", ".json", ".md"]
            .iter()
            .any(|e| w.ends_with(e))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tiers() {
        assert_eq!(classify("fix typo in README").tier, Tier::Easy);
        assert_eq!(classify("giải thích hàm này là gì").tier, Tier::Easy);
        assert_eq!(
            classify("Refactor the auth architecture across src/a.rs src/b.rs src/c.rs src/d.rs and fix the race condition").tier,
            Tier::Hard
        );
        assert_eq!(classify("add a --verbose flag to the CLI and wire it to the logger").tier, Tier::Medium);
    }
    #[test]
    fn model_tier() {
        assert_eq!(Tier::from_model("claude-haiku-5-5"), Tier::Easy);
        assert_eq!(Tier::from_model("claude-opus-5-5"), Tier::Hard);
        assert_eq!(Tier::from_model("claude-sonnet-5-5"), Tier::Medium);
    }
}
