require ["fileinto","imap4flags","mime"];
# rule:[Blocked senders]
if address :is "from" ["a@example.org","b@example.net"]
{
	fileinto "Junk";
	stop;
}
# rule:[Projects]
if header :mime :anychild :contains "content-disposition" "attachment"
{
	addflag "\\Seen";
	addflag "\\Flagged";
	fileinto "Projects/2027";
	stop;
}
