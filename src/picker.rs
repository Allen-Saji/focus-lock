use crate::brave::Target;
use crate::state::AllowedTab;
use anyhow::Result;
use inquire::MultiSelect;

struct Choice<'a>(&'a Target);

impl<'a> std::fmt::Display for Choice<'a> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let title = if self.0.title.is_empty() {
            "(no title)"
        } else {
            &self.0.title
        };
        let url = truncate(&self.0.url, 60);
        write!(f, "{title}  |  {url}")
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub fn pick(targets: &[Target]) -> Result<Vec<AllowedTab>> {
    let choices: Vec<Choice> = targets.iter().map(Choice).collect();
    let chosen = MultiSelect::new("Pick the tabs you want to stay locked to:", choices)
        .with_help_message("space toggles, enter confirms, ctrl-c cancels")
        .prompt()?;
    Ok(chosen
        .into_iter()
        .map(|c| AllowedTab {
            target_id: c.0.id.clone(),
            url: c.0.url.clone(),
            title: c.0.title.clone(),
        })
        .collect())
}
