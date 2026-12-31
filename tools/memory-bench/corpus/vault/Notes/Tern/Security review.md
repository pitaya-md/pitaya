# Security review of Tern

Done by two outside people over a week. The full text is in the shared drive.

<!-- filler en 5 -->

## Findings

The session cookie of Tern had no `SameSite` attribute. Fixed the same day.

An old administrator account was still active after its owner had left. We now check the list on the
first Monday of each quarter.

<!-- filler en 4 -->

## Accepted risks

Export files are not encrypted on the server. They are removed after one hour, and the reviewers agreed
that this is enough for now.
