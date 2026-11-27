# Spend and budget layers share a shape, but they must render differently and
# are tuned separately, so a shared builder would grow an option for every
# difference between them.

defmodule AdsWeb.Charts.Pacing do
  # Spend is what happened, so it's a solid line with a point per day.
  defp spend_layer(days) do
    %{
      mark: %{type: "line", point: true, strokeWidth: 2},
      data: %{values: Enum.map(days, &%{date: &1.date, value: &1.spend})},
      encoding: %{
        x: %{field: "date", type: "temporal"},
        y: %{field: "value", type: "quantitative", title: "Spend"},
        color: %{value: "#2563eb"}
      }
    }
  end
end
