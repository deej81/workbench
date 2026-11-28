defmodule App.Repo.Migrations.DropRequests do
  use Ecto.Migration

  def up do
    drop table(:requests)
  end

  def down do
    create table(:requests, primary_key: false) do
      add :id, :uuid, primary_key: true, null: false, default: fragment("gen_random_uuid()")
      add :email, :citext, null: false
      add :name, :text

      timestamps(type: :timestamptz, inserted_at: :created_at)
    end

    create unique_index(:requests, [:email])
  end
end
