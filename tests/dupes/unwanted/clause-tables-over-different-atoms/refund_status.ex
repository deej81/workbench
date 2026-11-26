defmodule Shop.RefundStatus do
  def label(:requested), do: "Requested"
  def label(:approved), do: "Approved"
  def label(:rejected), do: "Rejected"
  def label(:returned), do: "Item returned"
  def label(:issued), do: "Refund issued"
  def label(:settled), do: "Settled"
end
