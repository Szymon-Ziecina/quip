//! Calculator (`=`), based on `qalc`.
use crate::system;

/// Rewrites "15% of 240", which `qalc` would interpret as a remainder.
fn rewrite(text: &str) -> String {
    if let Some((percent, of)) = text.split_once("% of ")
        && percent.trim().parse::<f64>().or_else(|_| percent.trim().replace(',', ".").parse()).is_ok()
    {
        return format!("({}) * {}%", of.trim(), percent.trim());
    }
    text.trim().into()
}

pub async fn evaluate(text: &str) -> Option<String> {
    let args = ["qalc", "-t", "-m", "1500", "--", &rewrite(text)].map(String::from);
    let out = system::run(&args).await.ok()?;
    let last = out.lines().last()?.trim().replace('−', "-");
    (!last.is_empty() && !last.starts_with("error") && !last.starts_with("warning")).then_some(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_of() {
        assert_eq!(rewrite("15% of 240"), "(240) * 15%");
        assert_eq!(rewrite("7,5% of 80 + 20"), "(80 + 20) * 7,5%");
        assert_eq!(rewrite("12 inch to cm"), "12 inch to cm");
    }
}
