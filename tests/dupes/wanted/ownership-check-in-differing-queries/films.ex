defmodule Shop.Films do
  def list_orders(%Scope{user: %User{id: user_id}}, account_id, opts \\ []) do
    Repo.all(
      from o in Order,
        join: a in Account,
        on: o.account_id == a.id,
        where: a.id == ^account_id and a.user_id == ^user_id,
        order_by: [desc: o.inserted_at, desc: o.id],
        limit: ^Keyword.get(opts, :limit, @order_history_limit),
        preload: :film
    )
  end
end
