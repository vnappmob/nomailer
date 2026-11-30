# The ManageSieve server refuses the password over TLS. Synthetic.
S: "IMPLEMENTATION" "Example ManageSieve"
S: "SIEVE" "fileinto imap4flags"
S: "SASL" ""
S: "STARTTLS"
S: "VERSION" "1.0"
S: OK
C: STARTTLS
S: OK
T: tls
S: "IMPLEMENTATION" "Example ManageSieve"
S: "SIEVE" "fileinto imap4flags"
S: "SASL" "PLAIN"
S: "VERSION" "1.0"
S: OK
C: AUTHENTICATE "PLAIN" "AHVzZXJAZXhhbXBsZS50ZXN0AHRlc3QtcGFzc3dvcmQ="
S: NO "Authentication failed."
