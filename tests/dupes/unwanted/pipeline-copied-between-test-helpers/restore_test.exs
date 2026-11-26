# Two test helpers build the same list. Test code is skipped, because
# tests are often written out in full on purpose.

defmodule ShopWeb.CartLiveTest do
  defp restore_cart(lv, cart_id) do
    lines =
      @basket
      |> Enum.take(8)
      |> Enum.with_index()
      |> Enum.map(fn {{sku, qty}, i} ->
        %{"gift" => if(rem(i, 2) == 0, do: "no", else: "yes"), "sku" => sku, "quantity" => qty}
      end)

    render_hook(lv, "restore", %{"cart" => cart_id, "lines" => lines})
  end
end
