require ["fileinto"];
# rule:[Newsletters]
if header :contains "subject" "newsletter"
{
	fileinto "Newsletters";
}
# rule:[All mail]
if true
{
	stop;
}
