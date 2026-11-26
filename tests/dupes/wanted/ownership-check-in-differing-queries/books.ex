# Each query repeats the check that the account belongs to the user, around
# clauses that differ. The check is an authorisation rule, so a shared query
# helper would keep every copy in step.

defmodule Shop.Books do
  def list_orders(%Scope{user: %User{id: user_id}}, account_id, opts \\ []) do
    Repo.all(
      from o in Order,
        join: a in Account,
        on: o.account_id == a.id,
        where: a.id == ^account_id and a.user_id == ^user_id,
        order_by: [desc: o.inserted_at, desc: o.id],
        limit: ^Keyword.get(opts, :limit, @order_history_limit)
    )
  end
end
