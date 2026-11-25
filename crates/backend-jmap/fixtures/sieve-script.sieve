require ["fileinto"];
if header :contains "subject" "[rule-test]" {
  fileinto "Test";
}
