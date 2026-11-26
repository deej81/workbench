defmodule Shop.Logging do
  defp level_defaults(options, verbosity) do
    case verbosity do
      :quiet -> set_quiet_log_defaults(options)
      :verbose -> set_verbose_log_defaults(options)
      :debug -> set_debug_log_defaults(options)
      :trace -> set_trace_log_defaults(options)
      nil -> options
      _ -> fail("unknown :verbosity named #{inspect(verbosity)}")
    end
  end
end
