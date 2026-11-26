defmodule Shop.Order do
  def update_shipping_field(%Order{} = order, key, initial, fun)
      when is_binary(key) and is_binary(initial) and is_function(fun, 1) do
    case get_shipping_field(order, key) do
      [] -> put_shipping_field(order, key, initial)
      [current | _] -> put_shipping_field(order, key, fun.(current))
    end
  end
end
