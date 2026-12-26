#!/usr/bin/perl -T
# anathema-login-audio: keeps the login window from using more than a processor for nothing.
# audiomxd asks for audioaccessoryd, which runs only in a user's session. With nobody logged in its own client code says
# no at once ("No user logged in"), audiomxd takes that for a service that died and has recovered, and asks again,
# thousands of times a second: 0.8 of a processor, and 0.4 more in configd, which it asks each time who is logged in.
# macOS on a Mac does that too, after a logout. Apple's feature flag for this (SmartRoutingMacOS) is read at boot only
# and takes AirPods switching and apps' audio sessions with it.
# So while nobody is logged in, and only if audiomxd is seen to do it, audiomxd is stopped for 100 ms and runs for 10,
# over and over. Its services stay, whoever asks it something waits a tenth of a second at most, nothing is written to
# disk, and at a login it is let go before the user's first program starts.
use strict;
use warnings;
use IPC::Open2;
use POSIX 'WNOHANG';
$ENV{PATH} = '/usr/bin:/bin:/usr/sbin:/sbin';
delete @ENV{qw(IFS CDPATH ENV BASH_ENV)};

my ($STOP, $RUN) = (0.1, 0.01);
my $KEY = 'State:/Users/ConsoleUser';
my $held = 0;    # the audiomxd that is stopped now

sub let_go { kill 'CONT', $held if $held; $held = 0 }
$SIG{$_} = sub { let_go(); exit 0 } for qw(TERM INT HUP);
$SIG{PIPE} = 'IGNORE';
END { let_go() }

# by path and owner, so that no other program of that name is touched
sub audiomxd { my ($p) = `ps -Axo pid=,user=,comm=` =~ m{^\s*(\d+)\s+_audiomxd\s+/usr/libexec/audiomxd$}m; $p }

# seconds of processor time so far, undef if it is gone
sub used {
	my $s = 0;
	my ($t) = `ps -o time= -p $_[0]` =~ /([\d:.]+)/ or return;
	$s = $s * 60 + $_ for split /:/, $t;
	$s;
}

# audiomxd's own question: does the console belong to a user? Without a clear answer: yes, and it is left alone.
sub nobody {
	my $r = `echo 'show $KEY' | scutil`;
	return 1 if $r =~ /^\s*No such key/m;
	return 0 if $r !~ /^<dictionary> \{/m;
	$r !~ /^  Name : (?!(?:loginwindow|root)$)/m;
}

# one that is still stopped, should helper and guard have been killed together
if (my $p = audiomxd()) { kill 'CONT', $p }

# The guard: its pipe closes when this program ends, however that happens, and then it lets audiomxd go. launchd starts
# this again only after seconds, or never if somebody tried to remove the job, and a stopped audiomxd means no sound.
pipe(my $alive, my $alive_w) or die "pipe: $!";
my $guard = fork // die "fork: $!";
if (!$guard) {
	$SIG{$_} = 'IGNORE' for qw(TERM INT HUP);
	close $alive_w;
	my $p = audiomxd();
	while (sysread $alive, my $told, 64) { ($p) = $told =~ /(\d+)\n$/ }
	kill 'CONT', $p if $p;
	exit 0;
}
close $alive;

my $pid = open2(my $out, my $in, 'scutil');
syswrite $in, "n.add $KEY\nn.watch\n";
my $fd = '';
vec($fd, fileno($out), 1) = 1;

# waits; true if the console's user may have changed meanwhile
sub changed {
	my $n = select(my $r = $fd, undef, undef, $_[0]);
	return 0 if $n <= 0;
	let_go();
	# without scutil no login would be seen: end, launchd starts this again
	sysread($out, my $line, 4096) or exit 1;
	1;
}

# A first sound right after sleep needs audiomxd at full speed: it is left alone for a while after a wake. No wait here
# is longer than 3 s while nobody is logged in, so a clock that moved on by much more means the machine slept.
my $HOLD = 30;
sub now { time }
my ($seen, $until) = (now(), 0);
sub woke {
	my $t = now();
	my $w = $t - $seen > 5;
	$seen = $t;
	$until = $t + $HOLD if $w;
	$w;
}

my $told = 0;
while (1) {
	if (!nobody()) { $told = 0; changed(undef); $seen = now(); next }
	woke();
	if (now() < $until) { changed(1); next }
	my $p = audiomxd();
	my $before = $p ? used($p) : undef;
	next if changed(1);
	my $after = $p ? used($p) : undef;
	if (!defined $before || !defined $after || $after - $before < 0.3) { changed(3); next }
	# never without the guard: launchd starts both again
	exit 1 if waitpid($guard, WNOHANG) or !syswrite $alive_w, "$p\n";
	system 'logger', '-t', 'anathema-login-audio', "nobody is logged in and audiomxd ($p) spins: slowed down" if $told != $p;
	$told = $p;
	# after a minute both questions are asked again: a login that was missed must not leave a user's sound slowed down
	for (1 .. 500) {
		$held = $p;    # before the signal: ended in between, let_go still wakes it
		kill 'STOP', $p or last;
		last if changed($STOP);
		let_go();
		last if woke() or changed($RUN);
	}
	$held = 0;
}
