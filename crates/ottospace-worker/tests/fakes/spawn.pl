# A process left behind, its pid written to the file named first, by mode:
#   group   stays in the job's process group, drops the mark; its parent exits: found by its group
#   pgrp    a group of its own in the job's session, drops the mark; its parent exits: found by
#           the session
#   orphan  a session of its own, its parent exits: found only by its mark (fd 4)
#   tree    a session of its own, drops the mark; its parent stays (run it in the background),
#           in the group and marked: found only through its parent
#   shed    a session of its own, drops the mark, its parent exits: found by nothing
use POSIX;
my ($file, $mode) = @ARGV;
my $pid = fork();
die "fork: $!" unless defined $pid;
if ($pid == 0) {
    if ($mode eq "pgrp") { POSIX::setpgid(0, 0) }
    elsif ($mode ne "group") { POSIX::setsid() }
    if ($mode ne "orphan") { POSIX::close($_) for 3..255 }
    exec "/bin/sleep", "300";
}
open(my $f, ">", "$file.tmp") or die "$file: $!";
print $f $pid;
close $f;
rename "$file.tmp", $file;
exec "/bin/sleep", "300" if $mode eq "tree";
exit 0;
