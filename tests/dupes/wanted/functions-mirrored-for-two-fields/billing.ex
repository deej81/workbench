# The same function written once for each field it works on.

defmodule Shop.Order do
  def update_billing_field(%Order{} = order, key, initial, fun)
      when is_binary(key) and is_binary(initial) and is_function(fun, 1) do
    case get_billing_field(order, key) do
      [] -> put_billing_field(order, key, initial)
      [current | _] -> put_billing_field(order, key, fun.(current))
    end
  end
end
