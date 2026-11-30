# ManageSieve (RFC 5804) on port 4190: the greeting offers STARTTLS and no
# SASL mechanism, TLS starts, the capabilities come again over TLS (with
# PLAIN), the client signs in with PLAIN and an initial response. Then a
# foreign script (active, named with a literal) and ours are listed, the
# foreign one is read, ours is replaced and activated, which deactivates
# the foreign script without deleting it. Shaped like a recorded exchange
# with a Dovecot test server on 2026-11-30; host, user, implementation
# string, greeting text and script content replaced.
S: "IMPLEMENTATION" "Example ManageSieve"
S: "SIEVE" "fileinto reject envelope vacation imap4flags copy include variables body mime"
S: "NOTIFY" "mailto"
S: "SASL" ""
S: "STARTTLS"
S: "VERSION" "1.0"
S: OK "Example ready."
C: STARTTLS
S: OK "Begin TLS negotiation now."
T: tls
S: "IMPLEMENTATION" "Example ManageSieve"
S: "SIEVE" "fileinto reject envelope vacation imap4flags copy include variables body mime"
S: "NOTIFY" "mailto"
S: "SASL" "PLAIN LOGIN"
S: "VERSION" "1.0"
S: OK "TLS negotiation successful."
C: AUTHENTICATE "PLAIN" "AHVzZXJAZXhhbXBsZS50ZXN0AHRlc3QtcGFzc3dvcmQ="
S: OK "Logged in."
C: LISTSCRIPTS
S: {9}
S: roundcube ACTIVE
S: "nomailer-rules"
S: OK "Listscripts completed."
C: GETSCRIPT "roundcube"
S: {#}
L: require ["fileinto"];
L: if header :contains "subject" "report" { fileinto "Reports"; }
S:
S: OK "Getscript completed."
C: PUTSCRIPT "nomailer-rules" {#+}
L: # nomailer-rules: generated; edit the rules in nomailer
L: require ["fileinto"];
C:
S: OK "PUTSCRIPT completed."
C: SETACTIVE "nomailer-rules"
S: OK "Setactive completed."
C: LISTSCRIPTS
S: "roundcube"
S: "nomailer-rules" ACTIVE
S: OK "Listscripts completed."
