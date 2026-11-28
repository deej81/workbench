// The usage text: the primer, and each command's help.

pub const PRIMER: &str = "\
workbench: code quality metrics and refactoring insights for this repo

  workbench init [--skill]       set up .workbench/, and optionally the agent skill
  workbench check [--base REV]   list problems your uncommitted changes introduced
  workbench validate [--warn]    list every value over a measure's fail limit
  workbench dupes                list duplicated code
  workbench layout               list features laid out unlike their siblings
  workbench coupling             list files apart that keep changing together
  workbench review ID --reason TEXT
                                 record a tool finding as reviewed and fine
  workbench report [--out PATH]  write an HTML report of metrics over git history
  workbench report --text        print the report as compact text, for agents
  workbench file PATH            print what workbench knows about one file
  workbench measure NAME PATH    print one measure of one file
  workbench trust                trust this repo's plugin measures to run, once reviewed
  workbench version              print the version and commit it was built from
";

pub fn help(command: &str) -> Option<&'static str> {
    Some(match command {
        "init" => {
            "\
workbench init [--skill]: set up .workbench/, and optionally the agent skill

  --skill  also install the Claude Code skill
"
        }
        "check" => {
            "\
workbench check [--base REV]: list problems your uncommitted changes introduced

  --base REV  compare with REV instead of HEAD, e.g. main to check a whole branch
"
        }
        "validate" => {
            "\
workbench validate [--warn]: list every value over a measure's fail limit

Unlike check, it covers every file, not only what changed. Exits 1 if there
are any failures.

  --warn  also list warnings, which don't fail it: values over a warn limit,
          findings of the tools .workbench/config.toml runs in check, and
          reviews of those tools' findings that match none now
"
        }
        "dupes" => "workbench dupes: list duplicated code\n",
        "layout" => "workbench layout: list features laid out unlike their siblings\n",
        "coupling" => "workbench coupling: list files apart that keep changing together\n",
        "review" => {
            "\
workbench review ID --reason TEXT: record a tool finding as reviewed and fine

IDs like dupes-a3f9 are printed with each finding. It's recorded in
.workbench/reviewed.toml, to commit, and left out of check, validate, dupes,
layout, coupling and the report until the code it's about changes, when
it's listed again with its reason.

  --reason TEXT  why it's fine, required
"
        }
        "report" => {
            "\
workbench report [--out PATH | --text]: write an HTML report of metrics over git history

  --out PATH  write it to PATH instead of .workbench/report.html
  --text      print the report as compact text, for agents
"
        }
        "file" => "workbench file PATH: print what workbench knows about one file\n",
        "measure" => {
            "\
workbench measure NAME PATH: print one measure of one file

  NAME  a built-in: function-lines or nesting-depth, printed per function as
        `name start-end value`, or file-lines, printed as a number. Or the name of
        any [[measure]] in .workbench/config.toml, like function_lines or a plugin,
        which must be trusted to run
"
        }
        "trust" => {
            "\
workbench trust: trust this repo's plugin measures to run, once reviewed

Plugin measures run commands from .workbench/config.toml, so they're skipped
until trusted. Changing a command, a file it names or anything in
.workbench/measures/ needs trusting again.
"
        }
        "version" => "workbench version: print the version and commit it was built from\n",
        _ => return None,
    })
}
