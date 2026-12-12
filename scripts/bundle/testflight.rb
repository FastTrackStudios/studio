#!/usr/bin/env ruby
# App Store Connect for scripts/bundle/testflight.sh: an app's records, by
# its bundle id (docs/apps.md: the existing app.fasttrackstudio.{ignition,
# session,signal} records). Reads ASC_KEY_ID, ASC_ISSUER_ID and ASC_KEY_PATH
# (airlock's ~/.appstoreconnect/config.env).
#
#   testflight.rb profile <bundle id> <out.mobileprovision>   its App Store profile
#   testflight.rb version <bundle id>                         its newest marketing version and build
#   testflight.rb tested  <bundle id> <build> <file>          What to Test from <file>, and the
#                                                             build added to the app's internal
#                                                             group (internal testers only)
#   testflight.rb state   <bundle id> <build>                 the build's processing state
require "openssl"; require "json"; require "base64"; require "net/http"; require "uri"

def jwt
  header = { alg: "ES256", kid: ENV.fetch("ASC_KEY_ID"), typ: "JWT" }
  now = Time.now.to_i
  payload = { iss: ENV.fetch("ASC_ISSUER_ID"), iat: now, exp: now + 900, aud: "appstoreconnect-v1" }
  seg = ->(h) { Base64.urlsafe_encode64(JSON.dump(h), padding: false) }
  input = "#{seg.call(header)}.#{seg.call(payload)}"
  key = OpenSSL::PKey::EC.new(File.read(ENV.fetch("ASC_KEY_PATH")))
  a = OpenSSL::ASN1.decode(key.sign(OpenSSL::Digest.new("SHA256"), input))
  r = a.value[0].value.to_s(2).rjust(32, "\x00"); s = a.value[1].value.to_s(2).rjust(32, "\x00")
  "#{input}.#{Base64.urlsafe_encode64(r + s, padding: false)}"
end
TOKEN = jwt

def api(method, path, body = nil)
  uri = URI("https://api.appstoreconnect.apple.com#{path}")
  req = { get: Net::HTTP::Get, post: Net::HTTP::Post, patch: Net::HTTP::Patch }.fetch(method).new(uri)
  req["Authorization"] = "Bearer #{TOKEN}"; req["Content-Type"] = "application/json"
  req.body = JSON.dump(body) if body
  res = Net::HTTP.start(uri.host, uri.port, use_ssl: true) { |h| h.request(req) }
  abort("#{method} #{path} -> #{res.code}\n#{res.body}") unless res.code.to_i.between?(200, 299)
  res.body.to_s.empty? ? {} : JSON.parse(res.body)
end

def app_of(bundle)
  api(:get, "/v1/apps?filter[bundleId]=#{bundle}")["data"].find { |a| a["attributes"]["bundleId"] == bundle } or abort("no App Store Connect app for #{bundle}")
end

def build_of(app, number)
  api(:get, "/v1/builds?filter[app]=#{app["id"]}&filter[version]=#{number}&limit=1")["data"].first
end

command, bundle, *rest = ARGV
case command
when "profile"
  out = rest.fetch(0)
  bid = api(:get, "/v1/bundleIds?filter[identifier]=#{bundle}")["data"].find { |b| b["attributes"]["identifier"] == bundle } or abort("no bundle id #{bundle}")
  profile = api(:get, "/v1/bundleIds/#{bid["id"]}/profiles?limit=50")["data"].find do |p|
    p["attributes"]["profileType"] == "IOS_APP_STORE" && p["attributes"]["profileState"] == "ACTIVE"
  end or abort("no active App Store profile for #{bundle}")
  File.binwrite(out, Base64.decode64(profile["attributes"]["profileContent"]))
  puts "#{profile["attributes"]["name"]} (#{profile["id"]}, until #{profile["attributes"]["expirationDate"]})"
when "version"
  app = app_of(bundle)
  version = api(:get, "/v1/preReleaseVersions?filter[app]=#{app["id"]}&sort=-version&limit=1")["data"].first
  build = api(:get, "/v1/builds?filter[app]=#{app["id"]}&sort=-uploadedDate&limit=1")["data"].first
  puts "#{version ? version["attributes"]["version"] : "none"} #{build ? build["attributes"]["version"] : "none"} app=#{app["id"]}"
when "state"
  build = build_of(app_of(bundle), rest.fetch(0))
  puts build ? build["attributes"]["processingState"] : "NOT_YET"
when "tested"
  number, file = rest
  app = app_of(bundle)
  build = build_of(app, number) or abort("no build #{number} yet")
  text = File.read(file, encoding: "UTF-8").strip
  loc = api(:get, "/v1/builds/#{build["id"]}/betaBuildLocalizations")["data"].find { |l| l["attributes"]["locale"] == "en-US" }
  if loc
    api(:patch, "/v1/betaBuildLocalizations/#{loc["id"]}", { data: { type: "betaBuildLocalizations", id: loc["id"], attributes: { whatsNew: text } } })
  else
    api(:post, "/v1/betaBuildLocalizations", { data: { type: "betaBuildLocalizations", attributes: { locale: "en-US", whatsNew: text },
                                                       relationships: { build: { data: { type: "builds", id: build["id"] } } } } })
  end
  puts "What to Test set"
  internal = api(:get, "/v1/apps/#{app["id"]}/betaGroups?limit=50")["data"].select { |g| g["attributes"]["isInternalGroup"] }
  abort("no internal group for #{bundle}") if internal.empty?
  internal.each do |group|
    if group["attributes"]["hasAccessToAllBuilds"]
      puts "#{group["attributes"]["name"]} (internal) gets every build"
      next
    end
    has = api(:get, "/v1/betaGroups/#{group["id"]}/builds?limit=50")["data"].map { |b| b["id"] }
    next if has.include?(build["id"])
    api(:post, "/v1/betaGroups/#{group["id"]}/relationships/builds", { data: [{ type: "builds", id: build["id"] }] })
    puts "added to #{group["attributes"]["name"]} (internal)"
  end
else
  abort("testflight.rb profile|version|state|tested <bundle id> …")
end
