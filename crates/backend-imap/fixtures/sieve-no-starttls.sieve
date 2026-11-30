# A ManageSieve server that offers no STARTTLS: the client leaves with
# LOGOUT and never sends the password. Synthetic.
S: "IMPLEMENTATION" "Example ManageSieve"
S: "SASL" "PLAIN"
S: "SIEVE" "fileinto imap4flags"
S: "VERSION" "1.0"
S: OK "Example ready."
C: LOGOUT
S: OK "Logout completed."
