# A test helper copied under a new name instead of shared.

defmodule Shop.CartTest do
  defp cart(items) do
    Enum.reduce(items, Cart.new(), fn {sku, qty}, cart ->
      {:ok, cart} = Cart.add(cart, %{sku: sku, quantity: qty})
      cart
    end)
  end
end
