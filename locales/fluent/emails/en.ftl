### Emails

emails-subscribed = You recieved this email because you are subscribed to { -service-name }.
emails-unsubscribe = Unsubscribe
  .text = If you wish to unsubscribe, please click on the link below.
  .copy = If you are having trouble clicking the '{ $action }' button, copy and paste the following URL into your browser:

emails-verify-email =
  .subject = Verify Email Address
  .greeting = Verify your email address
  .intro = Please verify your email address by clicking the button below.
  .action = Verify Email Address
  .outro = If you did not create an account, no further action is required.

emails-reset-password =
  .subject = Password Reset Requested
  .greeting = Reseting your password
  .intro =
    You are receiving this email because we received a password reset
    request for your account. Click the button below to reset your password.
  .action = Reset Password
  .expires = This password reset link will expire in { $count ->
    [1] 1 minute.
    *[other] { $count } minutes.
  }
  .outro = If you did not request a password reset, no further action is required.

emails-delete-account =
  .subject = Confirm Account Deletion
  .greeting = Confirm account deletion
  .intro = Please confirm that you want to delete your account by clicking the button below.
  .action = Delete My Account
  .outro = If you did not request account deletion, no further action is required.

emails-reset-grant =
  .subject = Password Reset Approved
  .greeting = Password reset approved
  .intro = Your password reset request has been approved. Continue in your browser; this email contains no link to follow.
  .outro = If you did not request a password reset, no further action is required.

emails-delete-grant =
  .subject = Account Deletion Approved
  .greeting = Account deletion approved
  .intro = Your account deletion request has been approved. Continue in your browser; this email contains no link to follow.
  .outro = If you did not request account deletion, no further action is required.

emails-invitation =
  .subject = Invitation to join { $site_name }
  .greeting = Hello, { $recipient_name }!
  .intro = { $sender_name } has invited you to join { $site_name }.
  .action = Accept the invitation
  .outro = If you were not expecting this invitation, you can ignore this email.

emails-one-time-code =
  .subject = Your One-Time Verification Code
  .greeting = Your one-time verification code
  .intro = Enter the one-time code below to continue signing in to your account.
  .expires = This code will expire in { $count ->
    [1] 1 minute.
    *[other] { $count } minutes.
  }
  .outro = If you did not request this code, you can ignore this email and review your account security.
