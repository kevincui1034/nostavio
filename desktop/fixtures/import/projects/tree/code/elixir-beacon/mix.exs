defmodule Beacon.MixProject do
  use Mix.Project

  def project do
    [app: :beacon, version: "0.1.0", deps: deps()]
  end

  def application do
    [extra_applications: [:logger]]
  end

  defp deps do
    [
      {:phoenix, "~> 1.7"},
      {:postgrex, ">= 0.0.0"},
      # {:redix, "~> 1.5"},
      {:absinthe, "~> 1.7"},
      {:fictional_lamps, "~> 0.1"}
    ]
  end
end
