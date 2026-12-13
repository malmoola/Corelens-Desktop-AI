//! What a turn cost, in US dollars, where the price is known.
//!
//! Anthropic's list prices per million tokens, as its pricing page gave
//! them when checked (https://platform.claude.com/docs/en/about-claude/pricing,
//! 2026-12-03): base input, output, a five-minute cache write and a cache
//! read. A model not listed here, and every OpenAI-compatible or Snowflake
//! model, has no price: the chat shows its tokens and says the price is not
//! known rather than guessing one. Ollama runs on this computer and costs
//! nothing per token.

use super::provider::Usage;

/// Dollars per million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub cache_write: f64,
    pub cache_read: f64,
}

const fn p(input: f64, output: f64, cache_write: f64, cache_read: f64) -> Price {
    Price {
        input,
        output,
        cache_write,
        cache_read,
    }
}

/// Model id prefix → price. The longest prefix that a model id starts with
/// wins, so a dated id (`claude-haiku-4-5-20251001`) finds its model.
const ANTHROPIC: &[(&str, Price)] = &[
    ("claude-fable-5-2", p(8.0, 40.0, 10.0, 0.20)),
    ("claude-mythos-5-2", p(8.0, 40.0, 10.0, 0.20)),
    ("claude-fable-5-1", p(10.0, 50.0, 12.50, 0.25)),
    ("claude-mythos-5-1", p(10.0, 50.0, 12.50, 0.25)),
    ("claude-fable-5", p(10.0, 50.0, 12.50, 1.0)),
    ("claude-mythos-5", p(10.0, 50.0, 12.50, 1.0)),
    ("claude-opus-5-5", p(4.0, 20.0, 5.0, 0.20)),
    ("claude-opus-5", p(5.0, 25.0, 6.25, 0.50)),
    ("claude-opus-4-8", p(5.0, 25.0, 6.25, 0.50)),
    ("claude-opus-4-7", p(5.0, 25.0, 6.25, 0.50)),
    ("claude-opus-4-6", p(5.0, 25.0, 6.25, 0.50)),
    ("claude-opus-4-5", p(5.0, 25.0, 6.25, 0.50)),
    ("claude-sonnet-5-5", p(2.0, 10.0, 2.50, 0.10)),
    ("claude-sonnet-5", p(2.0, 10.0, 2.50, 0.20)),
    ("claude-sonnet-4-6", p(3.0, 15.0, 3.75, 0.30)),
    ("claude-haiku-5-5", p(0.10, 0.50, 0.125, 0.01)),
    ("claude-haiku-4-5", p(1.0, 5.0, 1.25, 0.10)),
];

/// Haiku 5.5's price for a prompt over 100,000 tokens, cache included.
const HAIKU_5_5_LONG: Price = p(0.50, 2.50, 0.625, 0.05);
const HAIKU_5_5_LONG_FROM: u64 = 100_000;

/// The price of one request to this provider's model, if known.
pub fn price(provider: &str, model: &str, prompt_tokens: u64) -> Option<Price> {
    if provider != "anthropic" {
        return None;
    }
    let (id, price) = ANTHROPIC
        .iter()
        .filter(|(id, _)| model == *id || model.starts_with(&format!("{id}-")))
        .max_by_key(|(id, _)| id.len())?;
    if *id == "claude-haiku-5-5" && prompt_tokens > HAIKU_5_5_LONG_FROM {
        return Some(HAIKU_5_5_LONG);
    }
    Some(*price)
}

/// What one request cost, in millionths of a dollar: `None` where the
/// price is not known. `input_tokens` is every prompt token, cache reads
/// and writes included.
pub fn cost_micros(provider: &str, model: &str, u: &Usage) -> Option<u64> {
    if provider == "ollama" || provider == "local" {
        return Some(0);
    }
    let price = price(provider, model, u.input_tokens)?;
    let fresh = u
        .input_tokens
        .saturating_sub(u.cache_read_tokens + u.cache_write_tokens) as f64;
    // Dollars per million tokens is millionths of a dollar per token.
    let micros = fresh * price.input
        + u.cache_write_tokens as f64 * price.cache_write
        + u.cache_read_tokens as f64 * price.cache_read
        + u.output_tokens as f64 * price.output;
    Some(micros.round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(input: u64, output: u64, read: u64, write: u64) -> Usage {
        Usage {
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: read,
            cache_write_tokens: write,
            cost_micros: None,
        }
    }

    #[test]
    fn a_turn_is_priced_from_the_list_with_its_cache_apart() {
        // Opus 5.5: $4 in, $20 out, $5 cache write, $0.20 cache read per million.
        assert_eq!(
            cost_micros("anthropic", "claude-opus-5-5", &u(1_000_000, 0, 0, 0)),
            Some(4_000_000)
        );
        assert_eq!(
            cost_micros("anthropic", "claude-opus-5-5", &u(0, 1_000_000, 0, 0)),
            Some(20_000_000)
        );
        // 10,000 prompt tokens of which 8,000 read from the cache and 1,000
        // written to it: 1,000 × 4 + 1,000 × 5 + 8,000 × 0.2 + 500 × 20.
        assert_eq!(
            cost_micros(
                "anthropic",
                "claude-opus-5-5",
                &u(10_000, 500, 8_000, 1_000)
            ),
            Some(4_000 + 5_000 + 1_600 + 10_000)
        );
    }

    #[test]
    fn a_model_is_found_by_its_id_and_only_by_it() {
        assert_eq!(
            price("anthropic", "claude-haiku-4-5-20251001", 10).map(|p| p.input),
            Some(1.0),
            "a dated id"
        );
        assert_eq!(
            price("anthropic", "claude-opus-5", 10).map(|p| p.input),
            Some(5.0),
            "Opus 5, not 5.5"
        );
        assert_eq!(
            price("anthropic", "claude-opus-5-5", 10).map(|p| p.input),
            Some(4.0)
        );
        assert_eq!(price("anthropic", "claude-unknown-9", 10), None);
        assert_eq!(
            price("anthropic", "claude-opus-55", 10),
            None,
            "a different id that shares the start"
        );
        assert_eq!(
            cost_micros("openai", "gpt-anything", &u(10, 10, 0, 0)),
            None,
            "no price is guessed"
        );
        assert_eq!(
            cost_micros("ollama", "llama", &u(10_000, 10_000, 0, 0)),
            Some(0),
            "local"
        );
    }

    #[test]
    fn haiku_5_5_over_a_hundred_thousand_prompt_tokens_pays_the_long_price() {
        assert_eq!(
            price("anthropic", "claude-haiku-5-5", 100_000).map(|p| p.input),
            Some(0.10)
        );
        assert_eq!(
            price("anthropic", "claude-haiku-5-5", 100_001).map(|p| p.input),
            Some(0.50)
        );
    }
}
