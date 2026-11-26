# The same query copied verbatim into each module.

defmodule Shop.Books do
  def order_counts(%Scope{user: %User{id: user_id}}, account_id) do
    {placed, paid} =
      Repo.one(
        from o in Order,
          join: a in Account,
          on: o.account_id == a.id,
          where: a.id == ^account_id and a.user_id == ^user_id,
          select: {count(o.id), filter(count(o.id), o.paid == true)}
      )

    %{placed: placed, paid: paid}
  end
end
