# Functions written as one clause per value are tables, and tables over
# different values aren't copies.

defmodule Shop.OrderStatus do
  def label(:pending), do: "Awaiting payment"
  def label(:paid), do: "Paid"
  def label(:packed), do: "Packed"
  def label(:shipped), do: "On its way"
  def label(:delivered), do: "Delivered"
  def label(:cancelled), do: "Cancelled"
end
