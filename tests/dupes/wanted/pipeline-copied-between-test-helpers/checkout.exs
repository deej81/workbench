defmodule ShopWeb.CartLiveTest do
  defp check_out(lv, cart_id) do
    lines =
      @basket
      |> Enum.take(8)
      |> Enum.with_index()
      |> Enum.map(fn {{sku, qty}, i} ->
        %{"gift" => if(rem(i, 2) == 0, do: "no", else: "yes"), "sku" => sku, "quantity" => qty}
      end)

    render_click(lv, "checkout", %{"cart" => cart_id})
  end
end
