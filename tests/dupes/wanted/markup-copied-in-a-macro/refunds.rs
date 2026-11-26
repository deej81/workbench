fn refunds_table(rows: &[Row]) -> Markup {
    html! {
        @for (refund, reason, level) in &rows {
            tr class={ "hover:bg-base-200/50 " (row_class(*level)) } {
                td {
                    a class="link link-hover font-medium" href=(order_path(&refund.store, refund.number)) { (refund.title) }
                    " " a class="link link-hover opacity-50 font-mono text-xs" href=(refund.url) target="_blank" rel="noopener" { "#" (refund.number) " ↗" }
                }
                td { (reason) }
            }
        }
    }
}
