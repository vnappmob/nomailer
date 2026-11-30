# Deleting the active script: SETACTIVE "" first (an active script cannot
# be deleted, RFC 5804 section 2.10), then DELETESCRIPT. Errors carry
# response codes; the quota refusal of a PUTSCRIPT. Synthetic.
S: "IMPLEMENTATION" "Example ManageSieve"
S: "SIEVE" "fileinto imap4flags mime"
S: "SASL" ""
S: "STARTTLS"
S: "VERSION" "1.0"
S: OK
C: STARTTLS
S: OK
T: tls
S: "IMPLEMENTATION" "Example ManageSieve"
S: "SIEVE" "fileinto imap4flags mime"
S: "SASL" "PLAIN"
S: "VERSION" "1.0"
S: OK
C: AUTHENTICATE "PLAIN" "AHVzZXJAZXhhbXBsZS50ZXN0AHRlc3QtcGFzc3dvcmQ="
S: OK
C: LISTSCRIPTS
S: "nomailer-rules" ACTIVE
S: OK
C: SETACTIVE ""
S: OK
C: DELETESCRIPT "nomailer-rules"
S: OK
C: DELETESCRIPT "nomailer-rules"
S: NO (NONEXISTENT) "There is no script by that name."
C: PUTSCRIPT "big" {#+}
L: keep;
C:
S: NO (QUOTA/MAXSIZE) {#}
L: Script too large.
S:
C: GETSCRIPT "gone"
S: No (nonexistent) "No such script."
C: SETACTIVE "busy"
S: NO (TRYLATER) "Try again."
