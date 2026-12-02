pub mod scanner;
pub mod scoring;
pub mod velocity;

pub use scanner::{
    DiscoveryReport, DiscoveryWarning, build_radar_snapshot, build_stack_search_query,
    discover_candidates, generate_radar_snapshot, generate_radar_snapshot_with_warnings,
};
pub use scoring::{extract_repro_summary, score_candidate};
pub use velocity::{calculate_velocity_metrics, compute_repo_velocity};
