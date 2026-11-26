// Each report lists the same metrics with its own labels, so adding a metric
// means editing both lists.

fn write_html(html: &mut String, report: &Report) {
    let metrics: [(&str, Metric); 4] = [
        ("Files", |s| s.files as f64),
        ("Median file length (lines)", |s| s.median),
        ("Mean file length (lines)", |s| s.mean),
        ("Longest file (lines)", |s| s.max as f64),
    ];
    for (label, metric) in metrics {
        let _ = writeln!(html, "<tr><td>{label}</td><td>{}</td></tr>", metric(&report.stats));
    }
}
