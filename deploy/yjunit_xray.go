// Copyright YJunit contributors. MIT licensed integration with MPL-2.0 Xray.
package dispatcher

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/xtls/xray-core/common"
	"github.com/xtls/xray-core/common/buf"
	"github.com/xtls/xray-core/common/session"
	"github.com/xtls/xray-core/transport"
)

var yjunitIdentity = regexp.MustCompile(`^g-([1-9][0-9]*)-n-([1-9][0-9]*)-m-([0-9]+)$`)
var yjunitHTTP = &http.Client{Timeout: 2 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }, Transport: &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
	return (&net.Dialer{}).DialContext(ctx, "unix", os.Getenv("YJUNIT_ADMISSION_SOCKET"))
}}}

func yjunitManaged(ctx context.Context) *session.Inbound {
	in := session.InboundFromContext(ctx)
	if os.Getenv("YJUNIT_ADMISSION_SOCKET") == "" || in == nil || !strings.HasPrefix(in.Tag, "node-") {
		return nil
	}
	return in
}
func yjunitAdmission(ctx context.Context) error {
	in := yjunitManaged(ctx)
	if in == nil {
		return nil
	}
	if in.User == nil || in.Source.Address == nil || !in.Source.Address.Family().IsIP() {
		return errors.New("YJunit authenticated source required")
	}
	parts := yjunitIdentity.FindStringSubmatch(in.User.Email)
	if len(parts) != 4 || in.Tag != "node-"+parts[2] {
		return errors.New("YJunit invalid authorization identity")
	}
	grant, e1 := strconv.ParseInt(parts[1], 10, 64)
	node, e2 := strconv.ParseInt(parts[2], 10, 64)
	if e1 != nil || e2 != nil {
		return errors.New("YJunit invalid authorization identity")
	}
	data, _ := json.Marshal(map[string]any{"grant_id": grant, "node_id": node, "ip": in.Source.Address.IP().String()})
	req, err := http.NewRequestWithContext(ctx, "POST", "http://localhost/admit", bytes.NewReader(data))
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", "Bearer "+os.Getenv("YJUNIT_AGENT_TOKEN"))
	req.Header.Set("Content-Type", "application/json")
	response, err := yjunitHTTP.Do(req)
	if err != nil {
		return errors.New("YJunit device admission unavailable")
	}
	defer response.Body.Close()
	data, err = io.ReadAll(io.LimitReader(response.Body, 4097))
	var result struct {
		Allowed bool `json:"allowed"`
	}
	if err != nil || response.StatusCode != 200 || len(data) > 4096 || json.Unmarshal(data, &result) != nil || !result.Allowed {
		return errors.New("YJunit device admission denied")
	}
	return nil
}

type yjunitConnection struct {
	ID       string            `json:"id"`
	Metadata map[string]string `json:"metadata"`
	stop     func()
}

var yjunitActive = struct {
	sync.Mutex
	values map[string]*yjunitConnection
}{values: make(map[string]*yjunitConnection)}
var yjunitPatterns = map[string][]*regexp.Regexp{}

// A private Unix socket provides only connection snapshots and cancellation.
// It is never bound to the network. Missing/invalid configuration stops startup.
func init() {
	path := os.Getenv("YJUNIT_CONTROL_SOCKET")
	if path == "" {
		return
	}
	if !filepath.IsAbs(path) || os.Getenv("YJUNIT_ADMISSION_SOCKET") == "" {
		panic("invalid YJunit control configuration")
	}
	data, err := os.ReadFile(os.Getenv("YJUNIT_AUDIT_FILE"))
	if err != nil {
		panic("missing YJunit audit configuration")
	}
	var rules map[string][]string
	if json.Unmarshal(data, &rules) != nil {
		panic("invalid YJunit audit configuration")
	}
	for node, values := range rules {
		if len(values) > 64 {
			panic("too many YJunit content rules")
		}
		for _, value := range values {
			r, err := regexp.Compile(value)
			if err != nil {
				panic("invalid YJunit content rule")
			}
			yjunitPatterns[node] = append(yjunitPatterns[node], r)
		}
	}
	if stat, err := os.Lstat(path); err == nil {
		if stat.Mode()&os.ModeSocket == 0 {
			panic("YJunit control path is not a socket")
		}
		if conn, err := net.DialTimeout("unix", path, time.Second); err == nil {
			conn.Close()
			panic("YJunit control socket already active")
		}
		if os.Remove(path) != nil {
			panic("cannot replace YJunit control socket")
		}
	}
	listener, err := net.Listen("unix", path)
	if err != nil {
		panic("cannot listen on YJunit control socket")
	}
	if os.Chmod(path, 0600) != nil {
		listener.Close()
		panic("cannot protect YJunit control socket")
	}
	mux := http.NewServeMux()
	mux.HandleFunc("GET /connections", func(w http.ResponseWriter, r *http.Request) {
		yjunitActive.Lock()
		rows := make([]*yjunitConnection, 0, len(yjunitActive.values))
		for _, v := range yjunitActive.values {
			rows = append(rows, v)
		}
		yjunitActive.Unlock()
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]any{"connections": rows})
	})
	mux.HandleFunc("DELETE /connections/{id}", func(w http.ResponseWriter, r *http.Request) {
		yjunitActive.Lock()
		v := yjunitActive.values[r.PathValue("id")]
		yjunitActive.Unlock()
		if v != nil {
			v.stop()
		}
		w.WriteHeader(http.StatusNoContent)
	})
	server := &http.Server{Handler: mux, ReadHeaderTimeout: 3 * time.Second, WriteTimeout: 5 * time.Second, IdleTimeout: 15 * time.Second, MaxHeaderBytes: 4096}
	go func() {
		if server.Serve(listener) != http.ErrServerClosed {
			os.Exit(1)
		}
	}()
}
func yjunitObserve(ctx context.Context, link *transport.Link) func() {
	in := yjunitManaged(ctx)
	if in == nil {
		return func() {}
	}
	// Authorization has already succeeded before either Dispatch entry point.
	if in.User == nil {
		return func() {}
	}
	random := make([]byte, 16)
	if _, err := rand.Read(random); err != nil {
		common.Interrupt(link.Reader)
		common.Close(link.Writer)
		return func() {}
	}
	id := hex.EncodeToString(random)
	var once sync.Once
	finish := func() {
		once.Do(func() { yjunitActive.Lock(); delete(yjunitActive.values, id); yjunitActive.Unlock() })
	}
	stop := func() {
        if in.Conn != nil { _ = in.Conn.Close() }
		common.Interrupt(link.Reader)
		common.Interrupt(link.Writer)
		common.Close(link.Writer)
		finish()
	}
	patterns := yjunitPatterns[strings.TrimPrefix(in.Tag, "node-")]
	if len(patterns) > 0 {
		// Splice bypasses the userspace inspector, so disable it only on audited links.
		in.CanSpliceCopy = 3
		link.Reader = &yjunitReader{Reader: link.Reader, patterns: patterns, remaining: 16384, stop: stop}
	}
	value := &yjunitConnection{ID: id, Metadata: map[string]string{"user": in.User.Email, "sourceIP": in.Source.Address.IP().String()}, stop: stop}
	yjunitActive.Lock()
	yjunitActive.values[id] = value
	yjunitActive.Unlock()
	detach := context.AfterFunc(ctx, finish)
	return func() { detach(); finish() }
}

type yjunitReader struct {
	buf.Reader
	patterns  []*regexp.Regexp
	remaining int
	prefix    []byte
	stop      func()
}

func (r *yjunitReader) Interrupt() { common.Interrupt(r.Reader) }
func (r *yjunitReader) ReadMultiBuffer() (buf.MultiBuffer, error) {
	mb, err := r.Reader.ReadMultiBuffer()
	if len(mb) == 0 || r.remaining <= 0 {
		return mb, err
	}
	for _, b := range mb {
		data := b.Bytes()
		if len(data) > r.remaining {
			data = data[:r.remaining]
		}
		r.remaining -= len(data)
		r.prefix = append(r.prefix, data...)
		for _, pattern := range r.patterns {
			if pattern.Match(r.prefix) {
				buf.ReleaseMulti(mb)
				r.stop()
				return nil, errors.New("YJunit content rule rejected connection")
			}
		}
		// UDP packet boundaries must not form artificial cross-packet matches.
		if b.UDP != nil {
			r.prefix = nil
		}
	}
	if r.remaining <= 0 {
		r.prefix = nil
	}
	return mb, err
}
