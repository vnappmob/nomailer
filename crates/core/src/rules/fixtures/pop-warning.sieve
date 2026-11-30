require ["copy","fileinto","imap4flags"];
# rule:[Newsletters]
if header :contains "subject" "newsletter"
{
	fileinto "Newsletters";
}
# rule:[Supplier quotes]
if header :contains "from" "quotes@"
{
	fileinto "Quotes";
	stop;
}
# rule:[Archive a copy]
if header :contains "subject" "report"
{
	fileinto :copy "Reports";
}
# rule:[Flag the boss]
if header :contains "from" "boss@example.test"
{
	addflag "\\Flagged";
}
# rule:[Drop spam]
if header :matches "subject" "*viagra*"
{
	discard;
}
# rule:[Forward invoices]
if header :contains "subject" "invoice"
{
	redirect "books@example.test";
}
# rule:[Forward and keep]
if header :contains "subject" "order"
{
	redirect "shop@example.test";
	keep;
}
# rule:[Old filter]
if false # header :contains "subject" "old"
{
	fileinto "Old";
}
# rule:[Back to inbox]
if header :contains "subject" "inbox"
{
	fileinto "INBOX";
}
# rule:[Branches]
if header :contains "subject" "a"
{
	addflag "\\Seen";
}
else
{
	fileinto "Other";
}
