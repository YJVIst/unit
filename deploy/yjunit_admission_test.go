package anytls

import (
	"context"
	"crypto/tls"
	"errors"
	"fmt"
	"io"
	"net/http"
 "net"
 "path/filepath"
	"net/http/httptest"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func TestYJunitAdmissionResponses(t *testing.T) {
	for _, tc := range []struct {
		name      string
		statuses  []int
		bodies    []string
		wantCalls int
		allowed   bool
		denied    bool
	}{
		{"allowed", []int{200}, []string{`{"allowed":true}`}, 1, true, false},
		{"denied", []int{200}, []string{`{"allowed":false}`}, 1, false, true},
		{"temporary", []int{503, 200}, []string{`{}`, `{"allowed":true}`}, 2, true, false},
		{"persistent", []int{503, 503}, []string{`{}`, `{}`}, 2, false, false},
		{"retry-denied", []int{502, 200}, []string{`{}`, `{"allowed":false}`}, 2, false, true},
		{"unauthorized", []int{401}, []string{`{}`}, 1, false, false},
		{"forbidden", []int{403}, []string{`{}`}, 1, false, false},
		{"rate-limited", []int{429}, []string{`{}`}, 1, false, false},
		{"redirect", []int{307}, []string{`{}`}, 1, false, false},
		{"missing", []int{200}, []string{`{}`}, 1, false, false},
		{"null", []int{200}, []string{`{"allowed":null}`}, 1, false, false},
		{"malformed", []int{200}, []string{`<html>gateway</html>`}, 1, false, false},
		{"trailing", []int{200}, []string{`{"allowed":true}{}`}, 1, false, false},
		{"oversize", []int{200}, []string{`{"allowed":true,"padding":"` + strings.Repeat("x", 4096) + `"}`}, 1, false, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			var calls atomic.Int32
			var firstBody string
			var mu sync.Mutex
			s := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				mu.Lock()
				defer mu.Unlock()
				b, _ := io.ReadAll(r.Body)
				if r.Method != "POST" || r.Header.Get("Authorization") != "Bearer isolated-private-token" {
					t.Error("request authentication changed")
				}
				if calls.Load() == 0 {
					firstBody = string(b)
				} else if string(b) != firstBody {
					t.Error("retry changed admission identity")
				}
				i := int(calls.Load())
				if i >= len(tc.statuses) {
					i = len(tc.statuses) - 1
				}
				calls.Add(1)
				w.Header().Set("Location", "https://untrusted.invalid/token-target")
				w.WriteHeader(tc.statuses[i])
				_, _ = io.WriteString(w, tc.bodies[i])
			}))
			defer s.Close()
			original := yjunitClient
			defer func() { yjunitClient = original }()
			yjunitClient = s.Client()
			yjunitClient.CheckRedirect = original.CheckRedirect
			t.Setenv("YJUNIT_ADMISSION_URL", s.URL)
			t.Setenv("YJUNIT_AGENT_TOKEN", "isolated-private-token")
			err := yjunitAdmit(context.Background(), "g-7-n-3-m-10000", "192.0.2.1")
			if (err == nil) != tc.allowed || errors.Is(err, errYJunitDenied) != tc.denied || int(calls.Load()) != tc.wantCalls {
				t.Fatalf("allowed=%v err=%v calls=%d", err == nil, err, calls.Load())
			}
			if err != nil && (strings.Contains(err.Error(), s.URL) || strings.Contains(err.Error(), "isolated-private-token")) {
				t.Fatal("diagnostic leaked endpoint or credentials")
			}
		})
	}
}

func TestYJunitAdmissionTLSAndCancellation(t *testing.T) {
	var calls atomic.Int32
	s := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		_, _ = io.WriteString(w, `{"allowed":true}`)
	}))
	defer s.Close()
	original := yjunitClient
	defer func() { yjunitClient = original }()
	yjunitClient = &http.Client{Timeout: time.Second, Transport: &http.Transport{TLSClientConfig: &tls.Config{MinVersion: tls.VersionTLS12}}, CheckRedirect: original.CheckRedirect}
	t.Setenv("YJUNIT_ADMISSION_URL", s.URL)
	if err := yjunitAdmit(context.Background(), "g-1-n-1-m-10000", "192.0.2.1"); err == nil || !strings.Contains(err.Error(), "TLS verification") {
		t.Fatalf("untrusted controller was not rejected: %v", err)
	}
	if calls.Load() != 0 {
		t.Fatal("credentials reached untrusted server")
	}
	yjunitClient = s.Client()
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if yjunitAdmit(ctx, "g-1-n-1-m-10000", "192.0.2.1") == nil || calls.Load() != 0 {
		t.Fatal("cancelled request was admitted")
	}
	for _, identity := range []string{"", "1-n-1-m-10000", "g-0-n-1-m-10000", "g-1-n-0-m-10000"} {
		if yjunitAdmit(context.Background(), identity, "192.0.2.1") == nil {
			t.Fatal("invalid identity admitted")
		}
	}
	t.Setenv("YJUNIT_ADMISSION_URL", "http://127.0.0.1")
	if yjunitAdmit(context.Background(), "g-1-n-1-m-10000", "192.0.2.1") == nil {
		t.Fatal("plaintext controller accepted")
	}
}

func TestYJunitAdmissionIncompleteResponse(t *testing.T) {
	var calls atomic.Int32
	s := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		if calls.Load() == 1 {
			w.Header().Set("Content-Length", "100")
			_, _ = io.WriteString(w, `{"allowed":`)
			return
		}
		_, _ = fmt.Fprint(w, `{"allowed":true}`)
	}))
	defer s.Close()
	original := yjunitClient
	defer func() { yjunitClient = original }()
	yjunitClient = s.Client()
	t.Setenv("YJUNIT_ADMISSION_URL", s.URL)
	if err := yjunitAdmit(context.Background(), "g-1-n-1-m-10000", "192.0.2.1"); err != nil || calls.Load() != 2 {
		t.Fatalf("incomplete response retry: %v calls=%d", err, calls.Load())
	}
}

func TestYJunitPrivateSocketRelay(t *testing.T) {
 path:=filepath.Join(t.TempDir(),"admission.sock")
 listener,err:=net.Listen("unix",path)
 if err!=nil {t.Fatal(err)}
 var allow atomic.Bool;allow.Store(true)
 server:=&http.Server{Handler:http.HandlerFunc(func(w http.ResponseWriter,r *http.Request){
  if r.URL.Path!="/admit" || r.Header.Get("Authorization")!="Bearer private-test-token" {t.Error("relay identity missing")}
  fmt.Fprintf(w,`{"allowed":%t}`,allow.Load())
 })}
 go server.Serve(listener)
 defer server.Close()
 defer yjunitSocketClient.CloseIdleConnections()
 t.Setenv("YJUNIT_ADMISSION_URL","https://unreachable.invalid/api/agent/device-admit")
 t.Setenv("YJUNIT_ADMISSION_SOCKET",path)
 t.Setenv("YJUNIT_AGENT_TOKEN","private-test-token")
 if err:=yjunitAdmit(context.Background(),"g-1-n-1-m-10000","127.0.0.1");err!=nil {t.Fatal(err)}
 allow.Store(false)
 if err:=yjunitAdmit(context.Background(),"g-1-n-1-m-10000","127.0.0.1");!errors.Is(err,errYJunitDenied) {t.Fatalf("must preserve denial: %v",err)}
 server.Close();yjunitSocketClient.CloseIdleConnections()
 if err:=yjunitAdmit(context.Background(),"g-1-n-1-m-10000","127.0.0.1");err==nil {t.Fatal("disconnected relay must not grant access")}
}
