# Security

Only the latest release gets fixes.

## Report a problem

Please do not describe a vulnerability in a public issue. Use **Security → Report a vulnerability** in this repository. If that button is missing, open an issue that only asks for a private contact, without details.

Include the version, the operating system, the steps, and what an attacker could do.

## What matters most here

Task Winlu can end processes and control services, and it can ask for administrator rights for a single action. Ways to misuse that step (`taskwinlu --helper`) are especially important to report.
