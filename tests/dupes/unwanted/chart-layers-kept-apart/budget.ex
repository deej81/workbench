defmodule AdsWeb.Charts.Pacing do
  # Budget is a target, so it's dashed and unmarked to read as a guide.
  defp budget_layer(days) do
    %{
      mark: %{type: "line", point: false, strokeDash: [4, 4]},
      data: %{values: Enum.map(days, &%{date: &1.date, value: &1.budget})},
      encoding: %{
        x: %{field: "date", type: "temporal"},
        y: %{field: "value", type: "quantitative", title: "Budget"},
        color: %{value: "#9ca3af"}
      }
    }
  end
end
