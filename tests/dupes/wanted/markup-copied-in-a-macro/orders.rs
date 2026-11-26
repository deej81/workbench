// Two tables render their first cell with the same copied markup.

fn orders_table(orders: &[Order]) -> Markup {
    html! {
        @for order in orders {
            tr class="hover:bg-base-200/50" {
                td {
                    a class="link link-hover font-medium" href=(order_path(&order.store, order.number)) { (order.title) }
                    " " a class="link link-hover opacity-50 font-mono text-xs" href=(order.url) target="_blank" rel="noopener" { "#" (order.number) " ↗" }
                }
                td class="font-mono text-xs" { (order.buyer) }
            }
        }
    }
}
