# Each exception gives the protocol its own status and actions. The protocol
# gives every implementation this shape, so they share nothing that would
# change together. The Elixir form of trait-impls-holding-only-data.

defimpl Plug.Exception, for: Shop.OutOfStockError do
  def status(_exception), do: 409
  def actions(_exception), do: [%{label: "Restock", handler: {Shop.Stock, :restock, []}}]
end
