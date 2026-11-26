# The same function written as clauses, once for each field it works on. Each
# clause is too small to report alone, but together they're a copy.

defmodule Shop.Billing do
  def delete_billing_field(%Order{state: state}, _key) when state not in @open do
    raise AlreadyPlacedError
  end

  def delete_billing_field(%Order{billing: fields} = order, key)
      when is_binary(key) do
    %{order | billing: List.keydelete(fields, key, 0)}
  end

  def billing_country(order), do: order.billing[:country] || "GB"
end
