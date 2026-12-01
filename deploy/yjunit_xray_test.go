package dispatcher

import (
	"context"
	"encoding/json"
	"io"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"testing"

	"github.com/xtls/xray-core/common/buf"
	cn "github.com/xtls/xray-core/common/net"
	"github.com/xtls/xray-core/common/protocol"
	"github.com/xtls/xray-core/common/session"
)

func TestYJunitAdmission(t *testing.T) {
	path := filepath.Join(t.TempDir(), "admit.sock")
	t.Setenv("YJUNIT_ADMISSION_SOCKET", path)
	t.Setenv("YJUNIT_AGENT_TOKEN", "test-token")
	listener, err := net.Listen("unix", path)
	if err != nil {
		t.Fatal(err)
	}
	allowed := true
	server := &http.Server{Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer test-token" {
			t.Error("missing authentication")
		}
		var v struct {
			Grant int    `json:"grant_id"`
			Node  int    `json:"node_id"`
			IP    string `json:"ip"`
		}
		json.NewDecoder(r.Body).Decode(&v)
		if v.Grant != 7 || v.Node != 9 || v.IP != "192.0.2.1" {
			t.Errorf("wrong source %+v", v)
		}
		json.NewEncoder(w).Encode(map[string]bool{"allowed": allowed})
	})}
	go server.Serve(listener)
	defer server.Close()
	ctx := session.ContextWithInbound(context.Background(), &session.Inbound{Tag: "node-9", Source: cn.TCPDestination(cn.ParseAddress("192.0.2.1"), 123), User: &protocol.MemoryUser{Email: "g-7-n-9-m-15000"}})
	if err := yjunitAdmission(ctx); err != nil {
		t.Fatal(err)
	}
	allowed = false
	if yjunitAdmission(ctx) == nil {
		t.Fatal("denied access accepted")
	}
	bad := session.ContextWithInbound(context.Background(), &session.Inbound{Tag: "node-9"})
	if yjunitAdmission(bad) == nil {
		t.Fatal("anonymous access accepted")
	}
	server.Close()
	yjunitHTTP.CloseIdleConnections()
	if yjunitAdmission(ctx) == nil {
		t.Fatal("failed open")
	}
}

type yjunitTestReader struct{ chunks [][]byte }

func (r *yjunitTestReader) ReadMultiBuffer() (buf.MultiBuffer, error) {
	if len(r.chunks) == 0 {
		return nil, io.EOF
	}
	v := buf.MergeBytes(nil, r.chunks[0])
	r.chunks = r.chunks[1:]
	return v, nil
}
func TestYJunitBoundedAudit(t *testing.T) {
	stopped := false
	r := &yjunitReader{Reader: &yjunitTestReader{chunks: [][]byte{[]byte("xxFOR"), []byte("BIDDENxx")}}, patterns: []*regexp.Regexp{regexp.MustCompile("FORBIDDEN")}, remaining: 16384, stop: func() { stopped = true }}
	v, e := r.ReadMultiBuffer()
	buf.ReleaseMulti(v)
	if e != nil {
		t.Fatal(e)
	}
	v, e = r.ReadMultiBuffer()
	buf.ReleaseMulti(v)
	if e == nil || !stopped {
		t.Fatal("split payload bypassed audit")
	}
	r = &yjunitReader{Reader: &yjunitTestReader{chunks: [][]byte{make([]byte, 16384), []byte("FORBIDDEN")}}, patterns: r.patterns, remaining: 16384, stop: func() { t.Fatal("audit exceeded bound") }}
	v, _ = r.ReadMultiBuffer()
	buf.ReleaseMulti(v)
	if r.prefix != nil || r.remaining != 0 {
		t.Fatal("prefix retained")
	}
	v, _ = r.ReadMultiBuffer()
	buf.ReleaseMulti(v)
}
func TestMain(m *testing.M) { os.Exit(m.Run()) }
