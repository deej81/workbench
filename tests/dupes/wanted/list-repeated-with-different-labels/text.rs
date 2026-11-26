fn write_text(out: &mut String, report: &Report) {
    let metrics: [(&str, Metric); 4] = [
        ("files", |s| s.files as f64),
        ("median lines", |s| s.median),
        ("mean lines", |s| s.mean),
        ("max lines", |s| s.max as f64),
    ];
    for (label, metric) in metrics {
        let _ = writeln!(out, "{label}: {}", metric(&report.stats));
    }
}
