//! Demo / Simulation Mode placeholder for safe dry-run verification.

pub fn is_simulation_enabled() -> bool {
    std::env::var("AEGIS_SIMULATION_MODE")
        .map(|val| val.eq_ignore_ascii_case("true"))
        .unwrap_or(true)
}
