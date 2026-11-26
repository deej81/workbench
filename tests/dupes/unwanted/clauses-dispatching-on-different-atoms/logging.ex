# Two functions dispatching on atoms in their clauses' heads share a shape, but
# they configure different things and change independently. This is the
# clause form of case-tables-over-different-atoms.

defmodule Shop.Logging do
  defp level_defaults(options, :quiet), do: set_quiet_log_defaults(options)
  defp level_defaults(options, :verbose), do: set_verbose_log_defaults(options)
  defp level_defaults(options, :debug), do: set_debug_log_defaults(options)
  defp level_defaults(options, :trace), do: set_trace_log_defaults(options)
  defp level_defaults(options, nil), do: options
end
