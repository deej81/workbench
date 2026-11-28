# A later migration's down/0 recreates the table this one created. A migration
# never changes once it has run, so the copies can't drift apart.
defmodule App.Repo.Migrations.CreateRequests do
  use Ecto.Migration

  def change do
    create table(:requests, primary_key: false) do
      add :id, :uuid, primary_key: true, null: false, default: fragment("gen_random_uuid()")
      add :email, :citext, null: false
      add :name, :text

      timestamps(type: :timestamptz, inserted_at: :created_at)
    end

    create unique_index(:requests, [:email])
  end
end
