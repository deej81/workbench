# The same fixture copied into two test files. Test code is skipped, because
# tests are often written out in full on purpose.

defmodule Shop.ReportsTest do
  defp order!(account, attrs) do
    attrs =
      Enum.into(attrs, %{
        account_id: account.id,
        total: 50,
        quantities: [2, 3, 6, 7, 8, 11],
        shipping: :standard,
        paid: true,
        item_count: 2,
        notes: %{"lines" => []}
      })

    Repo.insert!(struct!(Shop.Order, attrs))
  end
end
