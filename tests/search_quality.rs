//! How good is search at finding the right file when a person asks in their own words, not the file's? A small fixed
//! office folder and fixed questions; the answer is a number per search mode, kept above a floor so it cannot slip.

use ergon_rs::{execute_tool, Config};
use serde_json::json;

/// (file, text). Each file is about one thing, the way a company's own folder is.
const DOCS: [(&str, &str); 10] = [
    ("returns.md", "Returns policy. A customer may send back unopened furniture within 30 days for a full refund. Opened items are refunded minus a 15 percent restocking fee. Custom orders cannot be returned."),
    ("delivery.md", "Delivery schedule. Trucks leave the warehouse at 6 AM Monday through Friday. Orders placed before noon ship the next morning. Oversized freight needs a liftgate and a signed delivery receipt."),
    ("warranty.md", "Warranty terms. Frames are covered for ten years against defects. Upholstery and moving parts are covered for two years. Damage from misuse or water is not covered."),
    ("install.md", "Installation checklist. Confirm the floor plan with the customer, check the loading dock access, bring torque wrenches, photograph each finished room, and collect the sign-off sheet."),
    ("pricing.md", "Price list notes. Dealer discount is 12 percent over 50 units. Quotes expire after 45 days. Freight is quoted separately and added to the invoice."),
    ("safety.md", "Warehouse safety. Forklift drivers must hold a current certification. Wear steel toe boots and a vest on the floor. Report spills and blocked exits to the shift lead at once."),
    ("onboarding.md", "New hire onboarding. Day one: badge, laptop, and email account. Week one: shadow a project manager. Month one: first review with the department head."),
    ("vendors.md", "Vendor contacts. Kessler Metal handles frames, Northwind Textiles supplies fabric, and Bolt Supply ships hardware. Net 30 payment terms apply to all three."),
    ("holidays.md", "Holiday calendar. The office is closed on New Year's Day, Memorial Day, the Fourth of July, Labor Day, Thanksgiving and the day after, and Christmas Day."),
    ("backups.md", "Computer backups. Files on the shared drive are copied every night at 2 AM and kept for 90 days. Ask the IT lead to restore a deleted file."),
];

/// (question, the file that answers it, whether it shares words with that file). The last five share none.
const ASKS: [(&str, &str, bool); 12] = [
    ("how many days do customers have to return furniture", "returns.md", true),
    ("what time do the trucks leave", "delivery.md", true),
    ("how long is the frame warranty", "warranty.md", true),
    ("what do we bring to an installation", "install.md", true),
    ("when do price quotes expire", "pricing.md", true),
    ("who can drive a forklift", "safety.md", true),
    ("which holidays are we closed", "holidays.md", true),
    ("what if a buyer changes their mind about a purchase", "returns.md", false),
    ("who do I tell when a sofa leg snaps", "warranty.md", false),
    ("who is allowed to operate the heavy lifting machines", "safety.md", false),
    ("is it cheaper if a shop buys a big batch", "pricing.md", false),
    ("someone deleted a spreadsheet by mistake, can it come back", "backups.md", false),
];

fn hit_at_3(cfg: &Config, mode: &str, share_words: bool) -> (usize, usize) {
    let asks: Vec<_> = ASKS.iter().filter(|a| a.2 == share_words).collect();
    let hits = asks
        .iter()
        .filter(|(q, file, _)| execute_tool(cfg, "search_vault", &json!({"query": q, "mode": mode, "limit": 3})).unwrap().contains(&format!("{file}:L")))
        .count();
    (hits, asks.len())
}

#[test]
fn search_finds_the_right_file_when_asked_in_a_persons_own_words() {
    let root = std::env::temp_dir().join(format!("ergon-search-quality-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data_dir = root.join("data");
    let cfg = Config { workspace_dir: data_dir.join("workspace"), memory_path: data_dir.join("memory.md"), data_dir, model_base_url: String::new(), model_id: String::new(), api_key: None };
    cfg.ensure_dirs().unwrap();
    for (file, text) in DOCS {
        std::fs::write(cfg.workspace_dir.join(file), text).unwrap();
    }
    let (words_bm25, n_words) = hit_at_3(&cfg, "bm25", true);
    let (words_hybrid, _) = hit_at_3(&cfg, "hybrid", true);
    let (meaning_bm25, n_meaning) = hit_at_3(&cfg, "bm25", false);
    let (meaning_hybrid, _) = hit_at_3(&cfg, "hybrid", false);
    println!("right file in the top 3. Questions that share words with the file: words only {words_bm25}/{n_words}, words plus meaning {words_hybrid}/{n_words}. Questions that share none: words only {meaning_bm25}/{n_meaning}, words plus meaning {meaning_hybrid}/{n_meaning}");
    assert!(words_hybrid >= n_words - 1, "search misses questions that share words with the file: {words_hybrid} of {n_words}");
    assert!(words_hybrid >= words_bm25 && meaning_hybrid >= meaning_bm25, "adding meaning made search worse");
    let _ = std::fs::remove_dir_all(root);
}
