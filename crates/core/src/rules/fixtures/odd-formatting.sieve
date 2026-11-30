/* A script someone wrote by hand. */
require "fileinto"; require ["imap4flags"]; # two requires on one line


# rule:[Name with ] bracket and "quotes"]
if header :contains "Subject" "a \" quote and \\ backslash" { addflag "\\Seen"; } # trailing
if exists "x-spam" { fileinto "Junk"; } elsif header :is "x-priority" "1" { addflag "\\Flagged"; }
else { keep; }
	if not header :contains "from" "boss" {
		if true { stop; }
	}
keep;stop;
# rule:[Multi-line test]
if allof (header :contains "from" "a",
          header :contains "to" "b")
{ fileinto "x"; }
# A comment at the end, no line end