# Filters for the test mailbox
# Written by webmail

require ["date","fileinto","imap4flags","relational","vacation","variables"];
set "EDITOR" "Roundcube (Managesieve)";
set "EDITOR_VERSION" "9.6";
# rule:[Away in December]
if allof (currentdate :zone "+0700" :value "ge" "date" "2026-12-20", currentdate :zone "+0700" :value "le" "date" "2026-12-31")
{
	vacation :days 1 :subject "Away" text:
I am away until January.
..A line that starts with a dot.
.
;
}
# rule:[Everything to Archive]
fileinto "Archive";
# rule:[Read receipts]
if header :is "subject" "Read: report"
{
	addflag ["\\Seen","\\Flagged"];
	stop;
}
# rule:[Big mail]
if size :over 10M
{
	discard;
	stop;
}
