defmodule Shop.CheckoutTest do
  defp fill(items) do
    Enum.reduce(items, Cart.new(), fn {sku, qty}, cart ->
      {:ok, cart} = Cart.add(cart, %{sku: sku, quantity: qty})
      cart
    end)
  end
end
