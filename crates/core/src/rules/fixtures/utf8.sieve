require ["fileinto"];
# rule:[Hoá đơn – Größe]
if header :contains "subject" "Hoá đơn"
{
	fileinto "&AMk-t&AOk-";
}
