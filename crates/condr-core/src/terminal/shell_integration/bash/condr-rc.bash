# The rc file Condr starts Git Bash and MSYS2's bash with on Windows (ADR 0080), in place
# of ~/.bashrc: what the wrapper in shell.rs does on Unix, from a file, since Windows has
# no /dev/fd to hand one over. It announces the integration before the person's own file
# when this bash gets marks (ADR 0059), and the marks start no fresh line (ADR 0080).
if ((BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4))); then
  builtin printf '\e]777;notify;condr://shell;integration\a'
fi
if [[ -r "$HOME/.bashrc" ]]; then source "$HOME/.bashrc"; fi
__condr_conpty=1
# Beside this file, whichever separator its path was given with.
source "${BASH_SOURCE[0]%condr-rc.bash}condr.bash"
