### Emails

emails-subscribed = 이 이메일은 { -service-name }을(를) 구독하여 발송되었습니다.
emails-unsubscribe = 구독 취소
  .text = 구독을 취소하려면 아래 링크를 눌러주세요.
  .copy = '{ $action }' 버튼을 누를 수 없다면 해당 URL을 브라우저에 복사해 직접 방문해주세요.

emails-verify-email =
  .subject = 이메일 주소 인증하기
  .greeting = 이메일 주소 인증
  .intro = 아래 버튼을 눌러 이메일 주소를 인증해주세요.
  .action = 이메일 주소 인증하기
  .outro = 계정을 생성한 적이 없다면 별다른 조치 없이 이 이메일을 무시하셔도 좋습니다.

emails-reset-password =
  .subject = 비밀번호 재설정 요청됨
  .greeting = 비밀번호 재설정
  .intro =
    이 이메일은 계정의 비밀번호 재설정 요청에 따라 발송되었습니다.
    비밀번호를 재설정하려면 아래 버튼을 누르세요.
  .action = 비밀번호 재설정하기
  .expires = 이 비밀번호 재설정 링크는 { $count ->
    [1] 1분 뒤 만료됩니다.
    *[other] { $count }분 뒤 만료됩니다.
  }
  .outro = 비밀번호 재설정을 요청한 적이 없다면 별다른 조치 없이 이 이메일을 무시하셔도 좋습니다.

emails-delete-account =
  .subject = 계정 삭제 확인
  .greeting = 계정 삭제 확인
  .intro = 아래 버튼을 눌러 계정 삭제를 확인해주세요.
  .action = 계정 삭제 확인
  .outro = 계정 삭제를 요청한 적이 없다면 별다른 조치 없이 이 이메일을 무시하셔도 좋습니다.

emails-reset-grant =
  .subject = 비밀번호 재설정 승인됨
  .greeting = 비밀번호 재설정 승인됨
  .intro = 비밀번호 재설정 요청이 승인되었습니다. 이 이메일에는 링크가 없으며, 브라우저에서 절차를 계속 진행해주세요.
  .outro = 비밀번호 재설정을 요청한 적이 없다면 별다른 조치가 필요하지 않습니다.

emails-delete-grant =
  .subject = 계정 삭제 승인됨
  .greeting = 계정 삭제 승인됨
  .intro = 계정 삭제 요청이 승인되었습니다. 이 이메일에는 링크가 없으며, 브라우저에서 절차를 계속 진행해주세요.
  .outro = 계정 삭제를 요청한 적이 없다면 별다른 조치가 필요하지 않습니다.

emails-invitation =
  .subject = { $site_name } 참여 초대
  .greeting = 안녕하세요, { $recipient_name }님!
  .intro = { $sender_name }님이 { $site_name }에 참여하도록 초대했습니다.
  .action = 초대 수락하기
  .outro = 이 초대를 받지 못했다면 이 이메일을 무시해도 됩니다.

emails-one-time-code =
  .subject = 일회용 인증 코드
  .greeting = 일회용 인증 코드
  .intro = 계정 로그인을 계속하려면 아래 일회용 코드를 입력해주세요.
  .expires = 이 코드는 { $count ->
    [1] 1분 뒤 만료됩니다.
    *[other] { $count }분 뒤 만료됩니다.
  }
  .outro = 이 코드를 요청하지 않았다면 이 이메일을 무시하고 계정 보안을 확인해주세요.
