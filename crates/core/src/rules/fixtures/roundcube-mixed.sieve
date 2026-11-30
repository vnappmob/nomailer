require ["copy","fileinto","imap4flags","mime","regex"];
# rule:[Harbor Supplies invoices]
if allof (header :contains "from" "harbor-supplies.example.test", header :contains "subject" "Invoice")
{
	addflag "\\Flagged";
	fileinto "Vendors";
}
# rule:[Forward deliveries to Duc]
if header :contains "subject" "delivery"
{
	redirect :copy "duc.pham@example.test";
}
# rule:[Pilot Users Group]
if allof (header :contains "to" "pilot@example.test")
{
	addflag "\\Seen";
	fileinto "Pilot users";
}
# rule:[Customs notices]
if anyof (header :regex "from" "^notice-[0-9]+@customs\\.example\\.test$", header :contains "subject" "customs")
{
	fileinto "Warehouse";
}
# rule:[Contract drafts]
if false # allof (header :contains "from" "bao.hoang@example.test", header :mime :anychild :contains "content-disposition" "attachment")
{
	addflag "\\Flagged";
}
