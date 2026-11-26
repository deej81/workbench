defmodule Shop.Shipping do
  def delete_shipping_field(%Order{state: state}, _key) when state not in @open do
    raise AlreadyPlacedError
  end

  def delete_shipping_field(%Order{shipping: fields} = order, key)
      when is_binary(key) do
    %{order | shipping: List.keydelete(fields, key, 0)}
  end

  def shipping_methods(order) do
    Enum.filter(@methods, &(&1.zone == order.shipping[:zone]))
  end
end
