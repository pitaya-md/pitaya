Pod::Spec.new do |s|
  s.name           = 'PitayaNative'
  s.version        = '1.0.0'
  s.summary        = 'Pitaya native helpers'
  s.description    = 'Security-scoped bookmarks, PDF text extraction and sync cryptography for Pitaya'
  s.author         = ''
  s.homepage       = 'https://pitaya.software'
  s.platforms      = { :ios => '16.4' }
  s.source         = { git: '' }
  s.static_framework = true
  s.dependency 'ExpoModulesCore'
  s.frameworks     = 'PDFKit', 'CryptoKit'
  s.source_files   = '**/*.swift'
end
