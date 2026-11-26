defimpl Plug.Exception, for: Shop.PaymentDeclinedError do
  def status(_exception), do: 402
  def actions(_exception), do: [%{label: "Retry", handler: {Shop.Payments, :retry, []}}]
end
