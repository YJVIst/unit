"""Bounded binary libpq parameters for large test fixtures; no SQL hex literals.
Uses libpq already required by psql. Never connects to a non-test database.
"""
import ctypes as c
import ctypes.util
import urllib.parse

def binary_sql(dsn, query, values):
    assert urllib.parse.urlsplit(dsn).path.endswith('_test'), 'Test DB required'
    lib=c.CDLL(ctypes.util.find_library('pq'))
    lib.PQconnectdb.argtypes=[c.c_char_p];lib.PQconnectdb.restype=c.c_void_p
    lib.PQstatus.argtypes=[c.c_void_p];lib.PQstatus.restype=c.c_int
    lib.PQfinish.argtypes=[c.c_void_p]
    lib.PQexecParams.argtypes=[c.c_void_p,c.c_char_p,c.c_int,c.c_void_p,c.POINTER(c.c_char_p),c.POINTER(c.c_int),c.POINTER(c.c_int),c.c_int];lib.PQexecParams.restype=c.c_void_p
    lib.PQresultStatus.argtypes=[c.c_void_p];lib.PQresultStatus.restype=c.c_int
    lib.PQclear.argtypes=[c.c_void_p]
    conn=lib.PQconnectdb(dsn.encode());result=None
    try:
        assert conn and lib.PQstatus(conn)==0,'Test DB connection failed'
        buffers=[c.create_string_buffer(v) for v in values]
        ptrs=(c.c_char_p*len(values))(*(c.cast(b,c.c_char_p) for b in buffers))
        lengths=(c.c_int*len(values))(*(len(v) for v in values))
        formats=(c.c_int*len(values))(*(1 for _ in values))
        result=lib.PQexecParams(conn,query.encode(),len(values),None,ptrs,lengths,formats,0)
        assert result and lib.PQresultStatus(result)==1,'Test binary parameter write failed'
    finally:
        if result:lib.PQclear(result)
        if conn:lib.PQfinish(conn)
