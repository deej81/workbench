use super::*;

mod cases;
mod languages;
mod namesakes;
mod reporting;
mod reviews;
mod values;

fn find_in(files: &[(&str, &str)]) -> Vec<Vec<String>> {
    let files = files
        .iter()
        .map(|(path, source)| (PathBuf::from(path), source.as_bytes().to_vec()));
    group(files)
        .groups
        .into_iter()
        .map(|group| {
            group
                .copies
                .iter()
                .map(|copy| {
                    let (start, end) = (copy.lines.start(), copy.lines.end());
                    format!("{}:{start}-{end}", copy.path.display())
                })
                .collect()
        })
        .collect()
}

const RUST_ORIGINAL: &str = r#"fn total(items: &[Item]) -> u32 {
    let mut sum = 0;
    for item in items {
        if item.active {
            sum += item.price * item.quantity;
        }
    }
    if sum > 100 {
        log("discount applied");
        sum -= 10;
    }
    sum
}
"#;

const TS_ORIGINAL: &str = r#"export function total(items: Item[]): number {
  let sum = 0;
  for (const item of items) {
    if (item.active) {
      sum += item.price * item.quantity;
    }
  }
  if (sum > 100) {
    console.log("discount applied");
    sum -= 10;
  }
  return sum;
}
"#;

const ELIXIR_ORIGINAL: &str = r#"defmodule Cart do
  def total(items) do
    sum =
      items
      |> Enum.filter(fn item -> item.active end)
      |> Enum.map(fn item -> item.price * item.quantity end)
      |> Enum.sum()

    if sum > 100 do
      Logger.info("discount applied")
      sum - 10
    else
      sum
    end
  end
end
"#;
